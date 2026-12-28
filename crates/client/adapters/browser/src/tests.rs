use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use plumage_client_app::{DesignPictures as _, DrawError};

use crate::Browsers;

const PICTURE: &[u8] = b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89\x00\x00\x00\x0d\x49\x44\x41\x54\x78\x9c\x63\xf8\xcf\xc0\xf0\x1f\x00\x05\x00\x01\xff\x89\x99\x3d\x1d\x00\x00\x00\x00\x49\x45\x4e\x44\xae\x42\x60\x82";

fn install(folder: &Path, name: &str, script: &str) {
    std::fs::create_dir_all(folder).unwrap();
    let program = folder.join(name);
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn path_of(folder: &Path) -> std::ffi::OsString {
    folder.as_os_str().to_owned()
}

#[tokio::test]
async fn draws_a_page_with_a_browser_the_machine_has() {
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    let model = home.path().join("model.png");
    std::fs::write(&model, PICTURE).unwrap();
    install(
        &bin,
        "chromium",
        &format!(
            "#!/bin/sh\nfor arg in \"$@\"; do\n  case \"$arg\" in\n    --screenshot=*) out=\"${{arg#--screenshot=}}\";;\n    file://*) page=\"${{arg#file://}}\";;\n  esac\ndone\ngrep -q \"script-src 'none'\" \"$page\" || exit 3\ncp {} \"$out\"\n",
            model.display()
        ),
    );
    let browsers = Browsers::new(home.path().join("cache"), Some(path_of(&bin)), Vec::new());

    let picture = browsers.draw("<p>hello</p>").await.unwrap();

    assert!(picture.starts_with(b"\x89PNG"));
}

#[tokio::test]
async fn says_which_browser_refused_and_what_it_said() {
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    install(
        &bin,
        "chromium",
        "#!/bin/sh\necho 'no display' >&2\nexit 7\n",
    );
    let browsers = Browsers::new(home.path().join("cache"), Some(path_of(&bin)), Vec::new());

    let refused = browsers.draw("<p>hello</p>").await.unwrap_err();

    let DrawError::Refused { browser, why } = refused else {
        panic!("expected a refusal, got {refused:?}");
    };
    assert_eq!(browser, "chromium");
    assert!(why.contains("no display"), "{why}");
}

#[tokio::test]
async fn says_so_when_there_is_no_browser_and_none_can_be_fetched() {
    let home = tempfile::tempdir().unwrap();
    let nothing = home.path().join("nothing");
    std::fs::create_dir_all(&nothing).unwrap();
    let browsers = Browsers::new(
        home.path().join("cache"),
        Some(path_of(&nothing)),
        Vec::new(),
    );

    let refused = browsers.draw("<p>hello</p>").await.unwrap_err();

    let DrawError::NoBrowser { why } = refused else {
        panic!("expected no browser, got {refused:?}");
    };
    assert!(why.contains("curl could not run"), "{why}");
}
