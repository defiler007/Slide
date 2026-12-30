// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::*;

#[test]
fn zstd_and_lz4_round_trip_through_slides_readers() {
    let sb = Sandbox::new("create-archive");
    let dir = sb.0.join("docs");
    fs::create_dir_all(dir.join("empty")).unwrap();
    fs::write(dir.join("a.txt"), "abc".repeat(40_000)).unwrap();
    fs::write(dir.join("b.txt"), "two").unwrap();
    let cancel = AtomicBool::new(false);
    let options = CompressOptions {
        cancel: &cancel,
        progress: &|_| {},
        local_time: &|_| None,
    };
    for (format, method) in [
        (Container::Zip, Method::Zstd),
        (Container::SevenZip, Method::Zstd),
        (Container::SevenZip, Method::Lz4),
    ] {
        for password in ["", "example"] {
            let mut config = Compression::new(format);
            config.method = method;
            config.password = password.into();
            config.threads = 2;
            let stem = format!("out-{}-{method:?}-{}", format.extension(), password.len());
            let dest = sb.0.join(&stem).with_extension(format.extension());
            let summary =
                compress_with(std::slice::from_ref(&dir), &dest, &options, &config).unwrap();
            assert_eq!((summary.files, summary.dirs, summary.skipped), (2, 2, 0));
            assert!(fs::read_dir(&sb.0).unwrap().all(|entry| {
                entry
                    .unwrap()
                    .path()
                    .extension()
                    .is_none_or(|ext| ext != "partial")
            }));
            let mut read = opts(&cancel, &|_| {});
            read.password = (!password.is_empty()).then_some(password);
            let out = sb.0.join(&stem);
            let kind = archive_kind(dest.to_str().unwrap()).unwrap();
            extract(&dest, &out, kind, &read).unwrap();
            assert!(out.join("docs/empty").is_dir());
            assert_eq!(
                fs::read_to_string(out.join("docs/a.txt")).unwrap(),
                "abc".repeat(40_000)
            );
            assert_eq!(fs::read_to_string(out.join("docs/b.txt")).unwrap(), "two");
        }
    }
}

#[test]
fn seven_zip_cancellation_and_conflicts_leave_no_partial_output() {
    let sb = Sandbox::new("cancel-seven");
    let source = sb.0.join("a.txt");
    fs::write(&source, "sample".repeat(40_000)).unwrap();
    let dest = sb.0.join("a.7z");
    let config = Compression::new(Container::SevenZip);
    let cancel = AtomicBool::new(false);
    let options = CompressOptions {
        cancel: &cancel,
        progress: &|_| cancel.store(true, Ordering::Relaxed),
        local_time: &|_| None,
    };
    let summary = compress_with(std::slice::from_ref(&source), &dest, &options, &config).unwrap();
    assert!(summary.cancelled);
    assert!(!dest.exists());
    assert_eq!(fs::read_dir(&sb.0).unwrap().count(), 1);
    cancel.store(false, Ordering::Relaxed);
    // Simulate a different application saving a file after we chose the name.
    let options = CompressOptions {
        progress: &|_| {
            fs::write(&dest, "old").unwrap();
        },
        ..options
    };
    assert!(matches!(
        compress_with(&[source], &dest, &options, &config),
        Err(ArchiveError::Exists { .. })
    ));
    assert_eq!(fs::read_to_string(dest).unwrap(), "old");
    assert_eq!(fs::read_dir(&sb.0).unwrap().count(), 2);
}

/// Others may read what is made in a folder they share, as any new file there.
#[cfg(unix)]
#[test]
fn a_new_archive_is_as_readable_as_any_new_file() {
    use std::os::unix::fs::PermissionsExt as _;
    let sb = Sandbox::new("mode-archive");
    let source = sb.0.join("a.txt");
    fs::write(&source, "one").unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let cancel = AtomicBool::new(false);
    let options = CompressOptions {
        cancel: &cancel,
        progress: &|_| {},
        local_time: &|_| None,
    };
    for format in [Container::Zip, Container::SevenZip] {
        let dest = sb.0.join("out").with_extension(format.extension());
        let config = Compression::new(format);
        compress_with(std::slice::from_ref(&source), &dest, &options, &config).unwrap();
        assert_eq!(mode(&dest), mode(&source), "{}", dest.display());
    }
}
