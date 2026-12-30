//! Fixed-seed adversarial inputs. No network, process environment changes or user profiles.
use crate::{config::visual, packs, quests, security, support};
use std::{
    fs,
    io::{Cursor, Write},
};

pub fn corpus() -> Vec<String> {
    let mut state = 0x6a09_e667_f3bc_c909_u64;
    let chars: Vec<_> = "\0\u{feff}\t\r\n{}[]\"\\#/:,=;*' abc123中💡\u{10ffff}\u{0301}"
        .chars()
        .collect();
    let mut cases = vec![
        String::new(),
        "[".repeat(4096) + &"]".repeat(4096),
        "x=".to_owned() + &"💡".repeat(16384),
        "abc:\0\n#x\r\nk = \"open ; #\nq: true\r\n".into(),
        "{\"a\":true,\"z\":\"中\"}".into(),
        "/* unterminated".into(),
    ];
    for len in 1..=96 {
        let mut s = String::new();
        for _ in 0..len {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            s.push(chars[(state % chars.len() as u64) as usize]);
        }
        cases.push(s);
    }
    cases
}

pub fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for &(name, bytes) in entries {
        z.start_file(
            name,
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated),
        )
        .unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn rc_stress_archives() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pack.zip");
    for name in [
        "../a",
        "..\\a",
        "/root",
        "C:\\a",
        "C:relative",
        "\\\\host\\a",
        "a/../b",
    ] {
        fs::write(&path, archive(&[(name, b"test")])).unwrap();
        assert!(security::validate_archive_safety(&path).is_err(), "{name}");
        security::scan_jar(&path);
    }
    fs::write(&path, archive(&[("data", &vec![0; 1_100_000])])).unwrap();
    assert!(security::validate_archive_safety(&path).is_err());
    fs::write(&path, b"PK\x03\x04\0").unwrap();
    assert!(security::validate_archive_safety(&path).is_err());
    security::scan_jar(&path);
}

#[test]
fn rc_stress_configs_and_logs() {
    for s in corpus() {
        for json in [false, true] {
            for f in visual::fields(&s, json) {
                f.apply(&mut s.clone());
            }
        }
        assert!(visual::diff(&s, &s).is_empty());
        let _ = visual::diff(&s, "foo=true\r\nbar:1\n");
        if s.len() < 1024 {
            packs::analyze_crash(&s, &Default::default());
        }
    }
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("mods")).unwrap();
    let path = dir.path().join("latest.log");
    fs::write(
        &path,
        format!(
            "{}\0Caused by: OutOfMemoryError\n\tat broken.(\u{1b}",
            "x".repeat(32_000)
        ),
    )
    .unwrap();
    let result = packs::diagnose(dir.path(), "fabric", Some(&path)).unwrap();
    assert!(!result.hints.is_empty());
    assert_eq!(result.errors[0].chars().count(), 380);
}

#[test]
fn rc_stress_quest_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let chapter = root.join("config/ftbquests/quests/chapters/test.snbt");
    let json = root.join("config/heracles/quests/test.json");
    for path in [&chapter, &json] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
    }
    for s in corpus().into_iter().take(24) {
        fs::write(
            &chapter,
            format!("{{\n\tquests: [\n\t\t{{\n\t\t\tid: \"A\"\n\t\t\ttitle: {s}"),
        )
        .unwrap();
        fs::write(&json, s).unwrap();
        let tree = quests::load_quest_tree(root);
        assert!(tree.ftb_installed && tree.heracles_installed);
    }
    fs::write(&chapter,"{\n\tquests: [\n\t\t{\n\t\t\tid: \"A\"\n\t\t\tx: NaNd\n\t\t\ty: 1e99d\n\t\t\tsize: -1f\n\t\t}\n\t]\n}").unwrap();
    fs::write(
        &json,
        r#"{"display":{"groups":{"test":{"position":[1e300,-1e300]}}}}"#,
    )
    .unwrap();
    let tree = quests::load_quest_tree(root);
    assert_eq!(tree.chapters.len(), 2);
    for q in tree.chapters.iter().flat_map(|ch| &ch.quests) {
        assert!(q.x.is_finite() && q.y.is_finite() && q.size.is_finite() && q.size > 0.);
    }
}

#[test]
fn rc_stress_support() {
    for s in corpus().into_iter().filter(|s| s.len() < 1024) {
        let out=support::sanitize_text(&format!("{s}\r\napi_key=rc-private\nBearer eyJabc.def.ghi\nhttps://discord.com/api/webhooks/12/rc-hook\n192.0.2.15\nC:\\Users\\RcWindows\\a\n/Users/RcMac/a\n/home/RcLinux/a\n{s}"));
        for secret in [
            "rc-private",
            "eyJabc",
            "rc-hook",
            "192.0.2.15",
            "RcWindows",
            "RcMac",
            "RcLinux",
        ] {
            assert!(!out.contains(secret), "{secret}");
        }
    }
}
