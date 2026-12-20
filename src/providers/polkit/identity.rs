//! Display data for the accounts that can authenticate.
//!
//! These describe *who authenticates*, never who is asking. The requester is
//! resolved separately in [`super::provenance`].

use std::path::Path;

use crate::prompt::Account;

/// Where AccountsService keeps user pictures.
const ICON_DIR: &str = "/var/lib/AccountsService/icons";

/// Build the display account for a Polkit identity string such as `unix-user:root`.
///
/// `current_user` and `real_name` describe the user running this process, the
/// only account whose display name is known without a system lookup.
pub fn account_for(label: &str, current_user: Option<&str>, real_name: Option<&str>) -> Account {
    // Anything that is not a plain user (group, netgroup) is shown by its
    // name part. Polkit normally expands groups into users itself.
    let name = label.split_once(':').map_or(label, |(_, name)| name);
    let display_name = (Some(name) == current_user)
        .then_some(real_name)
        .flatten()
        .filter(|n| !n.is_empty() && *n != name)
        .map(str::to_owned);
    Account {
        name: name.to_owned(),
        display_name,
        avatar_path: avatar_for(name, current_user, Path::new(ICON_DIR)),
    }
}

fn avatar_for(name: &str, current_user: Option<&str>, icon_dir: &Path) -> Option<String> {
    // A name is used as a file name, so anything that could leave the
    // directory is refused.
    if name.is_empty() || name.contains('/') || name.starts_with('.') {
        return None;
    }
    let candidate = icon_dir.join(name);
    let mut candidates = vec![candidate];
    if Some(name) == current_user
        && let Some(home) = std::env::var_os("HOME")
    {
        candidates.push(Path::new(&home).join(".face"));
    }
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unix_user_is_shown_by_its_account_name() {
        assert_eq!(account_for("unix-user:root", None, None).name, "root");
    }

    #[test]
    fn only_the_current_user_gets_a_display_name() {
        let ann = account_for("unix-user:ann", Some("ann"), Some("Ann Lee"));
        let root = account_for("unix-user:root", Some("ann"), Some("Ann Lee"));
        assert_eq!(ann.display_name.as_deref(), Some("Ann Lee"));
        assert_eq!(root.display_name, None);
    }

    #[test]
    fn a_name_that_could_leave_the_icon_directory_gets_no_avatar() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(avatar_for("../etc/passwd", None, dir.path()), None);
        assert_eq!(avatar_for(".hidden", None, dir.path()), None);
    }

    #[test]
    fn an_existing_icon_file_becomes_the_avatar() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("ann"), b"png").unwrap();
        assert!(
            avatar_for("ann", None, dir.path())
                .unwrap()
                .ends_with("/ann")
        );
        assert_eq!(avatar_for("bob", None, dir.path()), None);
    }
}
