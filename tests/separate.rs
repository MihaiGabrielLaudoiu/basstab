#[path = "../src/separate.rs"]
mod separate;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn stub_root() -> PathBuf {
    std::env::temp_dir().join("basstab-separate-stub")
}

fn write_executable(path: &Path, content: &str) {
    fs::write(path, content).unwrap();
    let mut perm = fs::metadata(path).unwrap().permissions();
    perm.set_mode(0o755);
    fs::set_permissions(path, perm).unwrap();
}

fn setup(tag: &str) {
    let root = stub_root();
    let bin = root.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let nice = bin.join("nice");
    write_executable(
        &nice,
        "#!/bin/bash\nprintf '%s\\n' \"$@\" > \"$BASESTAB_STUB_NICE\"\nexec demacs \"${@:4}\"\n",
    );
    let demacs = bin.join("demacs");
    write_executable(
        &demacs,
        "#!/bin/bash\nprintf '%s\\n' \"$@\" > \"$BASESTAB_STUB_ARGS\"\necho run >> \"$BASESTAB_STUB_COUNT\"\nout=; prev=; for a in \"$@\"; do [ \"$prev\" = -o ] && out=$a; prev=$a; done\nn=$(basename \"${@: -1}\"); n=${n%.*}\nmkdir -p \"$out/htdemucs/$n\"\necho fake-bass > \"$out/htdemucs/$n/bass.wav\"\nsleep 60 &\nsleep 0.5\n",
    );
    let path = std::env::var("PATH").unwrap();
    std::env::set_var("PATH", format!("{}:{}", bin.display(), path));
    let cache = std::env::temp_dir().join(format!("basstab-separate-cache-{}", tag));
    let _ = fs::remove_dir_all(&cache);
    fs::create_dir_all(&cache).unwrap();
    std::env::set_var("XDG_CACHE_HOME", &cache);
    let args = std::env::temp_dir().join(format!("basstab-separate-args-{}.txt", tag));
    let nice_args = std::env::temp_dir().join(format!("basstab-separate-nice-{}.txt", tag));
    let count = std::env::temp_dir().join(format!("basstab-separate-count-{}.txt", tag));
    let _ = fs::remove_file(&args);
    let _ = fs::remove_file(&nice_args);
    let _ = fs::remove_file(&count);
    std::env::set_var("BASESTAB_STUB_ARGS", &args);
    std::env::set_var("BASESTAB_STUB_NICE", &nice_args);
    std::env::set_var("BASESTAB_STUB_COUNT", &count);
}

fn sample_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("basstab-separate-t-{}", tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn assert_no_sleep() {
    for _ in 0..50 {
        // Solo el sleep del stub (60 s); hay otros `sleep` del sistema.
        let out = Command::new("pgrep")
            .arg("-f")
            .arg("^sleep 60$")
            .output()
            .unwrap();
        if out.status.code() == Some(1) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("quedan procesos sleep (demucs residual)");
}

fn make_wav(tag: &str) -> (PathBuf, PathBuf) {
    let dir = sample_dir(tag);
    let wav = dir.join("input.wav");
    fs::write(&wav, format!("audio-{}", tag).as_bytes()).unwrap();
    (dir, wav)
}

fn count_runs() -> String {
    let path = std::env::var("BASESTAB_STUB_COUNT").unwrap();
    fs::read_to_string(path).unwrap()
}

#[test]
fn separate_produce_bass() {
    let _g = TEST_LOCK.lock().unwrap();
    setup("t1");
    let (dir, wav) = make_wav("t1");
    let wav_s = wav.to_str().unwrap();
    let out = separate::separate(wav_s).expect("separate");
    assert_eq!(out, dir.join("bass.wav"));
    assert!(out.is_file());
    assert_eq!(fs::read_to_string(&out).unwrap(), "fake-bass\n");
    assert_eq!(count_runs(), "run\n");
    assert_no_sleep();
}

#[test]
fn cache_by_hash() {
    let _g = TEST_LOCK.lock().unwrap();
    setup("t2");
    let (_dir, wav) = make_wav("t2");
    let out1 = separate::separate(wav.to_str().unwrap()).unwrap();
    let out2 = separate::separate(wav.to_str().unwrap()).unwrap();
    assert_eq!(out1, out2);
    assert!(out2.is_file());
    assert_eq!(fs::read_to_string(&out2).unwrap(), "fake-bass\n");
    assert_eq!(count_runs(), "run\n");
    assert_no_sleep();
}

#[test]
fn un_solo_un_trabajo() {
    let _g = TEST_LOCK.lock().unwrap();
    setup("t3");
    let (_dir, wav) = make_wav("t3");
    let w = wav.to_str().unwrap().to_string();
    let h1 = {
        let w = w.clone();
        std::thread::spawn(move || separate::separate(&w).unwrap())
    };
    let h2 = std::thread::spawn(move || separate::separate(&w).unwrap());
    let o1 = h1.join().unwrap();
    let o2 = h2.join().unwrap();
    assert_eq!(o1, o2);
    assert!(o1.is_file());
    assert_eq!(count_runs(), "run\n");
    assert_no_sleep();
}

#[test]
fn wav_inexistente() {
    let _g = TEST_LOCK.lock().unwrap();
    setup("t4");
    let err = separate::separate("/nonexistent/basstab-no.wav").unwrap_err();
    assert!(err.contains("no existe"), "{err}");
}

#[test]
fn bass_path_del_wav() {
    let p = separate::bass_path(Path::new("/tmp/x/input.wav"));
    assert_eq!(p, PathBuf::from("/tmp/x/bass.wav"));
}
