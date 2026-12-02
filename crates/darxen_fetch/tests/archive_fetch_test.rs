//! `darxen-archive fetch` against the real AWS bucket. Needs the network:
//! `cargo test -p darxen_fetch --test archive_fetch_test -- --ignored`.

use std::{fs, process::Command};

#[test]
#[ignore = "downloads from the AWS archive"]
fn a_ten_minute_slice_of_ian_downloads_once() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("events.toml"),
        r#"
        [[event]]
        slug = "ian-slice"
        title = "Hurricane Ian, ten minutes"
        sites = ["KTBW"]
        start = "2022-09-28T19:00Z"
        end = "2022-09-28T19:10Z"
        products = "N0B"
        "#,
    )
    .unwrap();
    let run = || {
        let out = Command::new(env!("CARGO_BIN_EXE_darxen-archive"))
            .args(["fetch", "ian-slice", "--root"])
            .arg(root.path())
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };

    let first = run();
    let dir = root.path().join("ian-slice/KTBW/N0B");
    let mut files: Vec<String> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into()).collect();
    files.sort();
    // 19:01:42, 19:04:56 and 19:08:22 (see tests/data/archive/aws_tbw_n0b_2022092819.xml).
    assert_eq!(files, ["KTBW_N0B_20220928_190142.l3", "KTBW_N0B_20220928_190456.l3", "KTBW_N0B_20220928_190822.l3"]);
    assert!(first.contains("3 downloaded"), "{first}");
    let json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.path().join("ian-slice/event.json")).unwrap()).unwrap();
    assert_eq!(json["products_by_site"]["KTBW"]["products"]["N0B"]["count"], 3);
    assert_eq!(json["source"], "aws");
    let bytes = fs::read(dir.join(&files[0])).unwrap();
    assert!(bytes.starts_with(b"SDUS52 KTBW 281901"), "raw, WMO-framed");

    let second = run();
    assert!(second.contains("0 downloaded") && second.contains("3 present"), "{second}");
}
