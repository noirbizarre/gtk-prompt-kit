//! Best-effort requester provenance.
//!
//! Polkit gives the agent the PID of the subject in the request details. This
//! module turns it into a [`Requester`] for display. It is not evidence for
//! any authorisation decision: `/proc` can change under us, the PID can be
//! reused, and the process can lie about itself. So:
//!
//! * the process identity is its PID *and* start time, read before and after
//!   the ancestry walk, and the whole result is dropped if they differ;
//! * only names, never command-line arguments or environments, are read;
//! * every string is sanitised before it reaches the window;
//! * any failure produces a neutral, empty [`Requester`], never a guess.
//!
//! Collection runs separately from the authentication session and holds no
//! secret.

use std::os::unix::fs::MetadataExt;

use crate::prompt::{Fact, FactKind, Requester};

/// The keys Polkit may use for the requesting process, most specific first.
const PID_KEYS: &[&str] = &["polkit.subject-pid", "polkit.caller-pid"];

/// How many ancestors are listed. Deeper chains add noise, not information.
const MAX_ANCESTORS: usize = 5;

/// What is known about one process at one instant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcInfo {
    /// Process ID.
    pub pid: i32,
    /// Start time in clock ticks since boot. Distinguishes a reused PID.
    pub start_time: u64,
    /// Parent process ID.
    pub ppid: i32,
    /// Owner user ID.
    pub uid: u32,
    /// Short process name.
    pub comm: String,
    /// Executable path, when readable.
    pub exe: Option<String>,
    /// Working directory, when readable.
    pub cwd: Option<String>,
    /// Controlling terminal device, when the process has one.
    pub tty: Option<String>,
}

/// Where process data comes from. `/proc` in production, a fake in tests.
pub trait ProcSource {
    /// Read a process, or `None` if it is gone or unreadable.
    fn read(&self, pid: i32) -> Option<ProcInfo>;
}

/// Maps an executable to a desktop application.
pub trait AppResolver {
    /// A display name and optional icon for the executable, if a desktop
    /// entry matches it.
    fn resolve(&self, exe: Option<&str>, comm: &str) -> Option<(String, Option<String>)>;
}

/// Context for the privilege transition line.
#[derive(Clone, Debug, Default)]
pub struct Context {
    /// The home directory, abbreviated to `~` in paths.
    pub home: Option<String>,
}

/// Build the requester for a request.
///
/// Returns an empty [`Requester`] whenever the process cannot be established.
pub fn collect(
    details: &[(String, String)],
    source: &dyn ProcSource,
    apps: &dyn AppResolver,
    context: &Context,
) -> Requester {
    let Some(pid) = subject_pid(details) else {
        return Requester::default();
    };
    let Some(subject) = source.read(pid) else {
        return Requester::default();
    };

    let mut chain = vec![subject.clone()];
    let mut next = subject.ppid;
    while chain.len() <= MAX_ANCESTORS && next > 1 {
        // Guard against a cycle: a PID that repeats ends the walk.
        if chain.iter().any(|p| p.pid == next) {
            break;
        }
        let Some(parent) = source.read(next) else {
            break;
        };
        next = parent.ppid;
        chain.push(parent);
    }

    // The process may have exited and its PID been reused while the chain
    // was read. Everything collected would then describe an unrelated process.
    match source.read(pid) {
        Some(again) if again.start_time == subject.start_time => {}
        _ => return Requester::default(),
    }

    let resolved = chain
        .iter()
        .find_map(|p| apps.resolve(p.exe.as_deref(), &p.comm));

    let mut facts = Vec::new();
    if let Some(exe) = &subject.exe {
        facts.push(fact(FactKind::Executable, &abbreviate(exe, context)));
    }
    if chain.len() > 1 {
        let names: Vec<String> = chain.iter().map(|p| sanitize(&p.comm)).collect();
        facts.push(Fact {
            kind: FactKind::Ancestry,
            value: names.join(" \u{2190} "),
        });
    }
    if let Some(cwd) = &subject.cwd {
        facts.push(fact(FactKind::WorkingDirectory, &abbreviate(cwd, context)));
    }
    if let Some(tty) = &subject.tty {
        facts.push(fact(FactKind::Terminal, tty));
    }

    Requester {
        name: resolved.as_ref().map(|(name, _)| sanitize(name)),
        icon_name: resolved.and_then(|(_, icon)| icon),
        facts,
    }
}

/// The requesting process ID from the details, if present and plausible.
pub fn subject_pid(details: &[(String, String)]) -> Option<i32> {
    PID_KEYS.iter().find_map(|key| {
        details
            .iter()
            .find(|(k, _)| k == key)
            .and_then(|(_, v)| v.trim().parse::<i32>().ok())
            // PID 0 and negatives are not processes; 1 is init and never a requester.
            .filter(|pid| *pid > 1)
    })
}

fn fact(kind: FactKind, value: &str) -> Fact {
    Fact {
        kind,
        value: sanitize(value),
    }
}

fn abbreviate(path: &str, context: &Context) -> String {
    match &context.home {
        Some(home) if !home.is_empty() => match path.strip_prefix(home.as_str()) {
            // Only at a path boundary, so `/home/ann2` is not shortened by `/home/ann`.
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
            _ => path.to_owned(),
        },
        _ => path.to_owned(),
    }
}

/// Make untrusted text safe to display.
///
/// Control characters are dropped, and so are bidirectional overrides, which
/// can make a path read backwards to disguise it. Length is capped so a
/// hostile name cannot push the real message out of view.
pub fn sanitize(text: &str) -> String {
    const MAX_CHARS: usize = 200;
    let cleaned: String = text
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(*c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}')
        })
        .collect();
    if cleaned.chars().count() > MAX_CHARS {
        let mut shortened: String = cleaned.chars().take(MAX_CHARS).collect();
        shortened.push('\u{2026}');
        shortened
    } else {
        cleaned
    }
}

/// Reads `/proc`.
#[derive(Debug, Default)]
pub struct Procfs;

impl ProcSource for Procfs {
    fn read(&self, pid: i32) -> Option<ProcInfo> {
        let base = format!("/proc/{pid}");
        // The directory owner is the process's effective user ID.
        let uid = std::fs::metadata(&base).ok()?.uid();
        let stat = std::fs::read_to_string(format!("{base}/stat")).ok()?;
        let (comm, ppid, start_time) = parse_stat(&stat)?;
        let link = |name: &str| {
            std::fs::read_link(format!("{base}/{name}"))
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
        };
        Some(ProcInfo {
            pid,
            start_time,
            ppid,
            uid,
            comm,
            exe: link("exe"),
            cwd: link("cwd"),
            // Only a real device counts: a pipe or file is not a terminal.
            tty: link("fd/0").filter(|p| p.starts_with("/dev/pts/") || p.starts_with("/dev/tty")),
        })
    }
}

/// Parse `/proc/<pid>/stat` into (comm, ppid, starttime).
///
/// `comm` may contain spaces and parentheses, so the fields are located from
/// the *last* closing parenthesis.
fn parse_stat(stat: &str) -> Option<(String, i32, u64)> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let comm = stat.get(open + 1..close)?.to_owned();
    let rest: Vec<&str> = stat.get(close + 1..)?.split_whitespace().collect();
    // After `comm`: state(0) ppid(1) ... starttime is field 22 overall, index 19 here.
    let ppid = rest.get(1)?.parse().ok()?;
    let start_time = rest.get(19)?.parse().ok()?;
    Some((comm, ppid, start_time))
}

/// Resolves applications through desktop entries.
#[derive(Debug, Default)]
pub struct DesktopApps;

impl AppResolver for DesktopApps {
    fn resolve(&self, exe: Option<&str>, comm: &str) -> Option<(String, Option<String>)> {
        use adw::gio::prelude::AppInfoExt;

        let wanted = exe
            .and_then(|e| e.rsplit('/').next())
            .map(|e| e.trim_end_matches(" (deleted)"))
            .filter(|e| !e.is_empty())
            .unwrap_or(comm);
        adw::gio::AppInfo::all().into_iter().find_map(|app| {
            if !app.should_show() {
                return None;
            }
            // Compare the program only, never its arguments.
            let program = app.commandline()?;
            let program = program.to_string_lossy();
            let program = program.split_whitespace().next()?;
            let program = program.rsplit('/').next()?;
            (program == wanted).then(|| {
                let icon = app
                    .icon()
                    .and_then(|i| adw::gio::prelude::IconExt::to_string(&i))
                    .map(|s| s.to_string());
                (app.display_name().to_string(), icon)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;

    use super::*;

    fn proc(pid: i32, ppid: i32, comm: &str, start: u64) -> ProcInfo {
        ProcInfo {
            pid,
            start_time: start,
            ppid,
            uid: 1000,
            comm: comm.into(),
            exe: Some(format!("/usr/bin/{comm}")),
            cwd: Some("/home/ann/src".into()),
            tty: Some("/dev/pts/3".into()),
        }
    }

    #[derive(Default)]
    struct Fake {
        procs: RefCell<HashMap<i32, ProcInfo>>,
        // Replaces the subject after this many reads, to model a PID reused mid-collection.
        swap_after: Cell<Option<u32>>,
        reads: Cell<u32>,
    }

    impl ProcSource for Fake {
        fn read(&self, pid: i32) -> Option<ProcInfo> {
            self.reads.set(self.reads.get() + 1);
            if let Some(limit) = self.swap_after.get()
                && self.reads.get() > limit
                && pid == 100
            {
                let mut other = proc(100, 1, "intruder", 999);
                other.exe = None;
                return Some(other);
            }
            self.procs.borrow().get(&pid).cloned()
        }
    }

    struct Apps(Option<(String, Option<String>)>);
    impl AppResolver for Apps {
        fn resolve(&self, _: Option<&str>, comm: &str) -> Option<(String, Option<String>)> {
            // Only the terminal has a desktop entry.
            (comm == "alacritty").then(|| self.0.clone()).flatten()
        }
    }

    fn fake() -> Fake {
        let f = Fake::default();
        {
            let mut p = f.procs.borrow_mut();
            p.insert(100, proc(100, 90, "pkexec", 500));
            p.insert(90, proc(90, 80, "zsh", 400));
            p.insert(80, proc(80, 1, "alacritty", 300));
        }
        f
    }

    fn details(pid: &str) -> Vec<(String, String)> {
        vec![("polkit.subject-pid".into(), pid.into())]
    }

    fn terminal_app() -> Apps {
        Apps(Some(("Alacritty".into(), Some("Alacritty".into()))))
    }

    #[test]
    fn the_requester_is_resolved_from_the_subject_pid_and_its_ancestors() {
        let requester = collect(
            &details("100"),
            &fake(),
            &terminal_app(),
            &Context::default(),
        );
        assert_eq!(requester.name.as_deref(), Some("Alacritty"));
        let chain = requester
            .facts
            .iter()
            .find(|f| f.kind == FactKind::Ancestry)
            .unwrap();
        assert_eq!(chain.value, "pkexec \u{2190} zsh \u{2190} alacritty");
    }

    #[test]
    fn without_a_matching_desktop_entry_the_name_stays_unknown() {
        let requester = collect(&details("100"), &fake(), &Apps(None), &Context::default());
        assert_eq!(requester.name, None);
        assert_eq!(requester.icon_name, None);
        assert!(!requester.facts.is_empty());
    }

    #[test]
    fn missing_or_invalid_pids_give_a_neutral_requester() {
        for d in [
            vec![],
            details("abc"),
            details("0"),
            details("-4"),
            details("1"),
        ] {
            assert_eq!(
                collect(&d, &fake(), &terminal_app(), &Context::default()),
                Requester::default()
            );
        }
    }

    #[test]
    fn an_exited_process_gives_a_neutral_requester() {
        assert_eq!(
            collect(
                &details("4242"),
                &fake(),
                &terminal_app(),
                &Context::default()
            ),
            Requester::default()
        );
    }

    #[test]
    fn a_pid_reused_during_collection_discards_everything() {
        let source = fake();
        // The first read and the ancestry reads see the real process; the last read sees another.
        source.swap_after.set(Some(3));
        assert_eq!(
            collect(
                &details("100"),
                &source,
                &terminal_app(),
                &Context::default()
            ),
            Requester::default()
        );
    }

    #[test]
    fn a_parent_loop_ends_the_walk_instead_of_hanging() {
        let source = Fake::default();
        source.procs.borrow_mut().insert(100, proc(100, 90, "a", 1));
        source.procs.borrow_mut().insert(90, proc(90, 100, "b", 1));
        let requester = collect(&details("100"), &source, &Apps(None), &Context::default());
        assert!(requester.facts.iter().any(|f| f.kind == FactKind::Ancestry));
    }

    #[test]
    fn the_caller_pid_key_is_a_fallback() {
        let d = vec![("polkit.caller-pid".to_owned(), "100".to_owned())];
        assert_eq!(subject_pid(&d), Some(100));
    }

    #[test]
    fn paths_under_the_home_directory_are_shortened_only_at_a_boundary() {
        let context = Context {
            home: Some("/home/ann".into()),
        };
        assert_eq!(abbreviate("/home/ann/src", &context), "~/src");
        assert_eq!(abbreviate("/home/ann", &context), "~");
        assert_eq!(abbreviate("/home/ann2/src", &context), "/home/ann2/src");
    }

    #[test]
    fn hostile_text_loses_control_characters_and_direction_overrides() {
        assert_eq!(sanitize("a\u{202E}b\nc\u{7}d"), "abcd");
    }

    #[test]
    fn overlong_text_is_cut_with_an_ellipsis() {
        let out = sanitize(&"x".repeat(500));
        assert_eq!(out.chars().count(), 201);
        assert!(out.ends_with('\u{2026}'));
    }

    #[test]
    fn markup_in_a_process_name_is_kept_as_plain_text() {
        assert_eq!(sanitize("<b>root</b>"), "<b>root</b>");
    }

    #[test]
    fn a_comm_with_parentheses_is_parsed_from_the_last_closing_one() {
        let stat = "123 (we) ird (name)) S 77 1 1 0 -1 4194560 0 0 0 0 0 0 0 0 20 0 1 0 987654 0 0";
        assert_eq!(
            parse_stat(stat),
            Some(("we) ird (name)".into(), 77, 987654))
        );
    }
}
