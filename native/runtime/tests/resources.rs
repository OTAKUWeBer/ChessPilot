use chesspilot_runtime::resources::*;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

// Parallel tests can read the same clock value on Windows; a counter keeps folders apart.
static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "chesspilot-resources-{}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        assert!(self
            .0
            .canonicalize()
            .unwrap()
            .starts_with(std::env::temp_dir().canonicalize().unwrap()));
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn portable_engine_storage_is_explicit_absolute_and_separate_from_bundled_assets() {
    let temp = Temp::new();
    let bundle = temp.0.join("temporary-bundle");
    let profile = temp.0.join("persistent-profile");
    assert_eq!(stockfish_install_directory(&bundle, None).unwrap(), bundle);
    assert_eq!(
        stockfish_install_directory(&bundle, Some(&profile)).unwrap(),
        profile
    );
    assert!(stockfish_install_directory(&bundle, Some(std::path::Path::new("relative"))).is_err());
    assert!(!bundle.exists());
    assert!(!profile.exists());
}

#[test]
fn defaults_and_portable_config_preserve_user_content() {
    let temp = Temp::new();
    let portable = temp.0.join("portable");
    let user = temp.0.join("user");
    let path = config_file_path(&portable, &user).unwrap();
    assert_eq!(path, portable.join("engine_config.txt"));
    assert_eq!(
        engine_options(&fs::read_to_string(&path).unwrap()).unwrap(),
        [
            "setoption name Threads value 2",
            "setoption name Hash value 256"
        ]
    );
    fs::write(&path, "# user\nsetoption name Hash value 32\n").unwrap();
    assert!(!ensure_config_exists(&path).unwrap());
    assert!(fs::read_to_string(&path).unwrap().contains("value 32"));
    assert_eq!(
        load_options(&path).unwrap(),
        ["setoption name Hash value 32"]
    );
    fs::write(&path, vec![b'#'; 1024 * 1024 + 1]).unwrap();
    assert!(load_options(&path).is_err());
    let blocked = temp.0.join("file");
    fs::write(&blocked, "not a directory").unwrap();
    assert_eq!(
        config_file_path(&blocked, &user).unwrap(),
        user.join("engine_config.txt")
    );
}
#[test]
fn local_resources_options_and_missing_assets() {
    let temp = Temp::new();
    fs::write(temp.0.join("chess_detection.onnx"), b"fixture").unwrap();
    assert_eq!(
        resource_path("chess_detection.onnx", std::slice::from_ref(&temp.0)).unwrap(),
        temp.0.join("chess_detection.onnx")
    );
    assert!(resource_path("../chess_detection.onnx", std::slice::from_ref(&temp.0)).is_err());
    assert!(resource_path("missing", std::slice::from_ref(&temp.0)).is_err());
    assert_eq!(
        engine_options("\n # comment\nsetoption name Threads value 2\n")
            .unwrap()
            .len(),
        1
    );
    assert!(engine_options("quit").is_err());
    assert!(engine_options("setoption name Hash value 16\rquit").is_err());
    for invalid in [
        "setoption name ",
        "setoption name Hash value 0",
        "setoption name Threads value -1",
        "setoption name Threads value many",
        "setoption name Skill Level value 21",
        "setoption name UCI_Chess960 value true",
    ] {
        assert!(engine_options(invalid).is_err(), "{invalid}");
    }
    assert!(engine_options("setoption name Skill Level value 0\nsetoption name MultiPV value 2\nsetoption name UCI_Chess960 value false\nsetoption name Clear Hash").is_ok());
}

#[test]
#[ignore = "Requires CHESSPILOT_BUNDLE_TEST pointing to the isolated CMake bundle fixture"]
fn relocated_bundle_resolves_default_assets_without_checkout_paths() {
    if std::env::var_os("CHESSPILOT_BUNDLE_CHILD").is_some() {
        let exe = std::env::current_exe().unwrap();
        let directory = exe.parent().unwrap();
        let (model, runtime) = vision_paths(None, None).unwrap();
        assert_eq!(model, directory.join("chess_detection.onnx"));
        let name = if cfg!(windows) {
            "onnxruntime.dll"
        } else {
            "libonnxruntime.so"
        };
        assert_eq!(runtime, directory.join("lib").join(name));
        assert!(runtime.is_file());
        return;
    }
    let directory = PathBuf::from(std::env::var_os("CHESSPILOT_BUNDLE_TEST").unwrap())
        .canonicalize()
        .unwrap();
    let target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../target")
        .canonicalize()
        .unwrap();
    assert!(
        directory.starts_with(target),
        "Use an isolated bundle below native/target"
    );
    let name = if cfg!(windows) {
        "chesspilot-resource-probe.exe"
    } else {
        "chesspilot-resource-probe"
    };
    let executable = directory.join(name);
    assert!(!executable.exists());
    fs::copy(std::env::current_exe().unwrap(), &executable).unwrap();
    let result = std::process::Command::new(&executable)
        .args([
            "--exact",
            "relocated_bundle_resolves_default_assets_without_checkout_paths",
            "--ignored",
            "--nocapture",
        ])
        .env("CHESSPILOT_BUNDLE_CHILD", "1")
        .status();
    fs::remove_file(executable).unwrap();
    assert!(result.unwrap().success());
}
