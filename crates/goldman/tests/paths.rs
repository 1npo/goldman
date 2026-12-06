//! Where goldman keeps its files on each platform.

use std::path::PathBuf;

use goldman::config::{Env, Paths};

fn env(pairs: &[(&str, &str)]) -> Env {
    Env::from_pairs(pairs.iter().copied())
}

#[cfg(unix)]
mod unix {
    use super::*;

    #[test]
    fn defaults_follow_home() {
        let paths = Paths::from_env(&env(&[("HOME", "/home/u")]));

        assert_eq!(paths.home, PathBuf::from("/home/u"));
        assert_eq!(paths.config_dir, PathBuf::from("/home/u/.config/goldman"));
        assert_eq!(
            paths.data_dir,
            PathBuf::from("/home/u/.local/share/goldman")
        );
        assert_eq!(
            paths.lock_dir,
            PathBuf::from("/home/u/.local/state/goldman")
        );
        assert_eq!(
            paths.password_store,
            PathBuf::from("/home/u/.password-store")
        );
    }

    #[test]
    fn xdg_variables_move_the_directories() {
        let paths = Paths::from_env(&env(&[
            ("HOME", "/home/u"),
            ("XDG_CONFIG_HOME", "/cfg"),
            ("XDG_DATA_HOME", "/data"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ("PASSWORD_STORE_DIR", "/secrets"),
        ]));

        assert_eq!(paths.config_dir, PathBuf::from("/cfg/goldman"));
        assert_eq!(paths.data_dir, PathBuf::from("/data/goldman"));
        assert_eq!(paths.lock_dir, PathBuf::from("/run/user/1000/goldman"));
        assert_eq!(paths.password_store, PathBuf::from("/secrets"));
    }

    #[test]
    fn relative_or_empty_xdg_variables_are_ignored() {
        let paths = Paths::from_env(&env(&[
            ("HOME", "/home/u"),
            ("XDG_CONFIG_HOME", "relative/cfg"),
            ("XDG_DATA_HOME", ""),
            ("XDG_RUNTIME_DIR", "run"),
        ]));

        assert_eq!(paths.config_dir, PathBuf::from("/home/u/.config/goldman"));
        assert_eq!(
            paths.data_dir,
            PathBuf::from("/home/u/.local/share/goldman")
        );
        assert_eq!(
            paths.lock_dir,
            PathBuf::from("/home/u/.local/state/goldman")
        );
    }

    #[test]
    fn tilde_expands_to_home() {
        let paths = Paths::from_env(&env(&[("HOME", "/home/u")]));

        assert_eq!(paths.expand("~"), PathBuf::from("/home/u"));
        assert_eq!(
            paths.expand("~/money/g.db"),
            PathBuf::from("/home/u/money/g.db")
        );
        assert_eq!(paths.expand("/abs/g.db"), PathBuf::from("/abs/g.db"));
        assert_eq!(paths.expand("rel/g.db"), PathBuf::from("rel/g.db"));
    }
}

#[cfg(windows)]
mod windows {
    use super::*;

    #[test]
    fn everything_lives_under_appdata() {
        let paths = Paths::from_env(&env(&[
            ("APPDATA", r"C:\Users\u\AppData\Roaming"),
            ("USERPROFILE", r"C:\Users\u"),
        ]));

        let dir = PathBuf::from(r"C:\Users\u\AppData\Roaming\goldman");
        assert_eq!(paths.home, PathBuf::from(r"C:\Users\u"));
        assert_eq!(paths.config_dir, dir);
        assert_eq!(paths.data_dir, dir);
        assert_eq!(paths.lock_dir, dir);
        assert_eq!(
            paths.password_store,
            PathBuf::from(r"C:\Users\u\.password-store")
        );
    }

    #[test]
    fn xdg_variables_are_ignored() {
        let paths = Paths::from_env(&env(&[
            ("APPDATA", r"C:\Users\u\AppData\Roaming"),
            ("USERPROFILE", r"C:\Users\u"),
            ("XDG_CONFIG_HOME", r"D:\cfg"),
        ]));

        assert_eq!(
            paths.config_dir,
            PathBuf::from(r"C:\Users\u\AppData\Roaming\goldman")
        );
    }
}
