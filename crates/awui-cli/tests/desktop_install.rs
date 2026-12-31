//! `awui install desktop` against a release folder on disk (curl reads `file://`), never the network. One test in a
//! file of its own: it writes programs and runs them, which another thread's child process could make "busy".
#![cfg(target_os = "linux")]

use std::path::Path;

use awui_cli::{CliContext, CliOptions, run_with_io};
use awui_core::config::Env;
use sha2::{Digest, Sha256};

#[test]
fn the_released_client_is_checked_started_once_and_only_then_installed() {
    let dir = std::env::temp_dir().join(format!("awui-desktop-install-{}", rand::random::<u64>()));
    let version = env!("CARGO_PKG_VERSION");
    let release = dir.join(format!("releases/v{version}"));
    std::fs::create_dir_all(&release).unwrap();
    let asset = release.join(format!("awui-rune-{version}-{}-unknown-linux-gnu.zst", std::env::consts::ARCH));
    // A released client is large, which is how the installer knows its own: the script ends before the padding.
    let program = |script: &str| format!("#!/bin/sh\n{script}\nexit\n{}", "#".repeat(1 << 20));
    let publish = |script: &str| {
        let packed = zstd::encode_all(script.as_bytes(), 3).unwrap();
        let sum: String = Sha256::digest(&packed).iter().map(|byte| format!("{byte:02x}")).collect();
        std::fs::write(&asset, packed).unwrap();
        std::fs::write(asset.with_extension("zst.sha256"), format!("{sum}  awui-rune.zst\n")).unwrap();
    };
    let home = dir.join("home");
    let url = format!("file://{}/", dir.join("releases").display());
    let env = Env::from_pairs(&[("HOME", home.to_str().unwrap()), ("AWUI_RELEASES_URL", &url)]);
    let options = CliOptions::default();
    let awui = |args: &[&str]| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        let code = run_with_io(&args, &env, CliContext { options: &options, current_exe: Path::new("/nowhere/awui"), working_dir: &dir }, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    };
    let bin = home.join(".local/bin");
    let client = bin.join("awui-rune");
    let files = || std::fs::read_dir(&bin).map_or(0, |entries| entries.count());

    let (code, _, err) = awui(&["install", "desktop"]);
    assert_eq!((code, files()), (1, 0), "a version without a client installs nothing");
    assert!(err.contains("may have no desktop client") && err.contains("setup.sh --rune"), "{err}");

    let good = program(&format!("[ \"$1\" = --version ] && echo {version}"));
    publish(&good);
    let (code, out, err) = awui(&["install", "desktop"]);
    assert_eq!((code, files()), (0, 1), "{err}");
    assert!(out.contains("installed at"), "{out}");
    assert_eq!(std::fs::read_to_string(&client).unwrap(), good);

    // A client that cannot start here, then a damaged download: the one that works stays.
    publish(&program("echo 'libasound.so.2: cannot open shared object file' >&2\nexit 127"));
    let (code, _, err) = awui(&["install", "desktop"]);
    assert_eq!(code, 1);
    assert!(err.contains("libasound.so.2"), "{err}");
    publish(&good);
    std::fs::write(&asset, zstd::encode_all(&b"something else"[..], 3).unwrap()).unwrap();
    let (code, _, err) = awui(&["install", "desktop"]);
    assert_eq!(code, 1);
    assert!(err.contains("checksum"), "{err}");
    assert_eq!((files(), std::fs::read_to_string(&client).unwrap()), (1, good.clone()));

    let (code, out, _) = awui(&["uninstall", "desktop"]);
    assert_eq!((code, files()), (0, 0), "{out}");
    assert_eq!(awui(&["uninstall", "desktop"]).0, 0, "removing it twice is not a failure");

    // A checkout's link and a person's own launcher are neither replaced nor removed.
    publish(&good);
    std::os::unix::fs::symlink(dir.join("checkout-build"), &client).unwrap();
    for step in ["a link", "a launcher"] {
        for action in ["install", "uninstall"] {
            let (code, _, err) = awui(&[action, "desktop"]);
            assert_eq!(code, 1, "{action} over {step}");
            assert!(err.contains("built from source"), "{err}");
        }
        if step == "a link" {
            assert!(client.is_symlink());
            std::fs::remove_file(&client).unwrap();
            std::fs::write(&client, "#!/bin/sh\nexec mine\n").unwrap();
        }
    }
    assert_eq!(std::fs::read_to_string(&client).unwrap(), "#!/bin/sh\nexec mine\n");
    let _ = std::fs::remove_dir_all(dir);
}
