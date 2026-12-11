use super::*;

fn proc(pid: u32, parent: u32) -> Proc {
    Proc {
        pid,
        parent,
        name: format!("p{pid}"),
        ..Proc::default()
    }
}

fn look(roots: &[&str]) -> Look {
    Look {
        roots: roots.iter().map(PathBuf::from).collect(),
        ..Look::default()
    }
}

fn pids(found: &Found) -> Vec<u32> {
    found.game.iter().map(|p| p.pid).collect()
}

#[test]
fn wine_paths_on_drive_z_are_unix_paths() {
    assert_eq!(
        arg_path("Z:\\home\\me\\Games\\Foo\\foo.exe", None),
        Some(PathBuf::from("/home/me/Games/Foo/foo.exe"))
    );
    assert_eq!(
        arg_path("/usr/bin/foo", None),
        Some(PathBuf::from("/usr/bin/foo"))
    );
    assert_eq!(arg_path("C:\\windows\\foo.exe", None), None);
    assert_eq!(arg_path("--flag", None), None);
}

#[test]
fn drive_c_is_in_the_prefix() {
    assert_eq!(
        arg_path("C:\\Games\\Foo\\foo.exe", Some(Path::new("/pfx"))),
        Some(PathBuf::from("/pfx/drive_c/Games/Foo/foo.exe"))
    );
}

/// A program in the game's folder is the game, and so is what it starts,
/// wherever that runs from.
#[test]
fn the_game_and_what_it_started() {
    let procs = [
        Proc {
            exe: Some("/games/foo/foo".into()),
            ..proc(10, 1)
        },
        Proc {
            exe: Some("/usr/bin/helper".into()),
            ..proc(11, 10)
        },
        Proc {
            exe: Some("/usr/bin/other".into()),
            ..proc(12, 1)
        },
    ];
    let found = sort(&procs, &look(&["/games/foo"]), 99);
    assert_eq!(pids(&found), [10, 11]);
    assert_eq!(found.others, 0);
}

/// A Windows game, as Wine and Proton start it: the program's Wine's, and
/// the game's path is its first argument.
#[test]
fn a_wine_game_by_its_path() {
    let procs = [Proc {
        exe: Some("/opt/proton/files/bin/wine64-preloader".into()),
        args: vec!["Z:\\games\\foo\\foo.exe".into()],
        ..proc(10, 1)
    }];
    assert_eq!(pids(&sort(&procs, &look(&["/games/foo"]), 99)), [10]);
}

/// A terminal open in the game's folder, or an editor with one of its
/// files, only uses the game's files: it's never the game, so it's never
/// stopped.
#[test]
fn something_only_using_its_files_isnt_the_game() {
    let procs = [
        Proc {
            exe: Some("/usr/bin/bash".into()),
            cwd: Some("/games/foo".into()),
            ..proc(10, 1)
        },
        Proc {
            exe: Some("/usr/bin/vim".into()),
            args: vec!["vim".into(), "/games/foo/settings.ini".into()],
            ..proc(11, 10)
        },
    ];
    let found = sort(&procs, &look(&["/games/foo"]), 99);
    assert!(found.game.is_empty());
    assert_eq!(found.others, 2);
    assert!(found.anything());
}

/// What patchwork started is followed by its process group, though
/// Minecraft's Java isn't in the instance.
#[test]
fn a_launch_is_followed_by_its_group() {
    let procs = [
        Proc {
            group: Some(10),
            start: Some(500),
            exe: Some("/bin/sh".into()),
            ..proc(10, 99)
        },
        Proc {
            group: Some(10),
            exe: Some("/runtime/java".into()),
            ..proc(11, 10)
        },
    ];
    let launched = |start, follow| Launched {
        pid: 10,
        start: Some(start),
        boot: None,
        follow,
        at: Timestamp::UNIX_EPOCH,
        option: "game".into(),
        stop: None,
    };
    let mut look = look(&["/instances/x"]);
    look.launched = Some(launched(500, true));
    let found = sort(&procs, &look, 98);
    assert_eq!(pids(&found), [10, 11]);
    assert!(found.launched);
    // another process given the same id later
    look.launched = Some(launched(600, true));
    assert!(sort(&procs, &look, 98).game.is_empty());
    // Steam's command, which may have become the Steam client
    look.launched = Some(launched(500, false));
    assert!(sort(&procs, &look, 98).game.is_empty());
    // where when it started can't be told, the id may be another's by now
    look.launched = Some(Launched {
        start: None,
        ..launched(500, true)
    });
    assert!(sort(&procs, &look, 98).game.is_empty());
}

/// Patchwork, and whatever it was started from, are never the game, even
/// run from inside its folder.
#[test]
fn patchwork_is_never_the_game() {
    let procs = [
        Proc {
            exe: Some("/games/foo/launcher".into()),
            ..proc(10, 1)
        },
        Proc {
            exe: Some("/games/foo/patchwork".into()),
            ..proc(11, 10)
        },
    ];
    assert!(sort(&procs, &look(&["/games/foo"]), 11).game.is_empty());
}

#[cfg(target_os = "linux")]
mod live {
    use super::*;

    /// A process started in the game's folder counts as something running
    /// there, until it's gone.
    #[test]
    fn a_process_in_the_game_folder_is_running_there() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        let roots = [game.clone()];
        let elsewhere = [tmp.path().join("elsewhere")];
        assert_eq!(running_under(&roots), Some(false));
        let mut child = Command::new("sleep")
            .arg("30")
            .current_dir(&game)
            .spawn()
            .unwrap();
        assert_eq!(running_under(&roots), Some(true));
        assert_eq!(running_under(&elsewhere), Some(false));
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(running_under(&roots), Some(false));
    }

    /// Proton starts games with their path on drive Z:.
    #[test]
    fn a_wine_path_to_the_game_is_the_game_running() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        let wine = format!("Z:{}", game.join("game.exe").display()).replace('/', "\\");
        let mut child = Command::new("sh")
            .args(["-c", "sleep 30; true", &wine])
            .spawn()
            .unwrap();
        let found = find(&Look {
            roots: vec![game],
            ..Look::default()
        })
        .unwrap();
        assert!(found.game.iter().any(|p| p.pid == child.id()));
        child.kill().unwrap();
        child.wait().unwrap();
    }

    /// Stopping ends the game and what it started, and leaves a shell open
    /// in its folder alone.
    #[test]
    fn stopping_ends_the_game_but_not_a_shell_in_its_folder() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        let exe = game.join("game.sh");
        std::fs::write(&exe, "#!/bin/sh\nsleep 30\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut shell = Command::new("sleep")
            .arg("30")
            .current_dir(&game)
            .spawn()
            .unwrap();
        let mut child = Command::new(&exe).spawn().unwrap();
        let look = Look {
            roots: vec![game],
            ..Look::default()
        };
        // a script's program is its shell; it's found by its path, and
        // its `sleep` once it's started that
        let since = Instant::now();
        let mut found = find(&look).unwrap();
        while found.game.len() < 2 && since.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(50));
            found = find(&look).unwrap();
        }
        assert!(found.game.iter().any(|p| p.pid == child.id()));
        assert!(found.game.len() >= 2, "{found:?}");
        assert!(!found.game.iter().any(|p| p.pid == shell.id()));

        // reaped as it ends, as `Launch::spawn_then` does
        let reaper = std::thread::spawn(move || child.wait().unwrap());
        let stopped = stop(&look, None, Duration::from_secs(5)).unwrap();
        assert!(stopped.were >= 2);
        assert!(stopped.left.is_empty(), "{stopped:?}");
        assert!(!reaper.join().unwrap().success());
        assert!(matches!(shell.try_wait(), Ok(None)));
        shell.kill().unwrap();
        shell.wait().unwrap();
    }

    /// A launch is only followed in the run of the computer it was made
    /// in: after a restart, the same id and start can be another's.
    #[test]
    fn a_launch_from_before_a_restart_isnt_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let launched = Launched {
            pid: child.id(),
            start: start_of(child.id()),
            boot: boot_id(),
            follow: true,
            at: Timestamp::now(),
            option: "game".into(),
            stop: None,
        };
        assert!(launched.boot.is_some());
        let mut look = Look {
            roots: vec![tmp.path().to_owned()],
            launched: Some(launched.clone()),
            ..Look::default()
        };
        let found = find(&look).unwrap();
        assert!(found.launched);
        assert_eq!(pids(&found), [child.id()]);
        look.launched = Some(Launched {
            boot: Some("another".into()),
            ..launched
        });
        let found = find(&look).unwrap();
        assert!(!found.launched);
        assert!(found.game.is_empty());
        child.kill().unwrap();
        child.wait().unwrap();
    }
}
