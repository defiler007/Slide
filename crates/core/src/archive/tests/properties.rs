// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

use super::*;
use zip::CompressionMethod::{Deflated, Stored};

#[test]
fn mixed_zip_reads_the_directory_and_reports_the_codec_inside_aes() {
    let sb = Sandbox::new("properties-zip");
    let path = sb.0.join("misnamed.7z");
    let mut writer = zip::ZipWriter::new(File::create(&path).unwrap());
    let stored = SimpleFileOptions::default().compression_method(Stored);
    let deflate = SimpleFileOptions::default().compression_method(Deflated);
    writer.add_directory("dir/", stored).unwrap();
    writer
        .start_file(
            "dir/a",
            deflate.with_aes_encryption(zip::AesMode::Aes256, "test"),
        )
        .unwrap();
    writer.write_all(&[0; 1024]).unwrap();
    for name in ["b", "c"] {
        writer.start_file(name, stored).unwrap();
        writer.write_all(b"two").unwrap();
    }
    writer.finish().unwrap();

    let props = archive_properties(&path).unwrap();
    assert_eq!(props.format, "zip");
    assert_eq!(props.methods, ["Deflate", "Store"]);
    assert_eq!((props.files, props.folders), (Some(3), Some(1)));
    assert_eq!(props.unpacked_size, Some(1030));
    assert_eq!(props.encrypted, Some(true));
    assert_eq!(props.solid, Some(false));
    assert!(props.dictionary_sizes.is_empty());
    assert_eq!(props.blocks, None);
}

#[test]
fn zip_dictionaries_come_from_flags_or_unencrypted_lzma_headers() {
    let sb = Sandbox::new("properties-zip-codecs");
    let path = sb.0.join("codecs.zip");
    let mut writer = zip::ZipWriter::new(File::create(&path).unwrap());
    writer
        .start_file("x", SimpleFileOptions::default().compression_method(Stored))
        .unwrap();
    // A ZIP-LZMA header advertising 3 MiB, deliberately without a decodable stream.
    writer.write_all(&[9, 20, 5, 0, 93, 0, 0, 48, 0]).unwrap();
    writer.finish().unwrap();
    let mut bytes = fs::read(&path).unwrap();
    let central = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    for (method, flags, sizes) in [
        (14, 0, &[3 * 1024 * 1024][..]),
        (14, 1, &[]),
        (6, 0, &[4096]),
        (6, 2, &[8192]),
    ] {
        bytes[6] = flags;
        bytes[8] = method;
        bytes[central + 8] = flags;
        bytes[central + 10] = method;
        fs::write(&path, &bytes).unwrap();
        let props = archive_properties(&path).unwrap();
        assert_eq!(props.dictionary_sizes, sizes);
        assert_eq!(props.encrypted, Some(flags & 1 != 0));
    }
}

#[test]
fn empty_zip_has_known_zero_totals_and_invalid_zip_is_an_error() {
    let sb = Sandbox::new("properties-empty");
    let path = sb.0.join("empty.zip");
    write_zip(&path, &[]);
    let props = archive_properties(&path).unwrap();
    assert_eq!((props.files, props.folders), (Some(0), Some(0)));
    assert_eq!(props.unpacked_size, Some(0));
    assert_eq!(props.encrypted, Some(false));
    assert!(props.methods.is_empty());
    fs::write(&path, b"not a zip").unwrap();
    assert!(matches!(
        archive_properties(&path),
        Err(ArchiveError::NotZip { .. })
    ));
}

#[test]
fn seven_zip_distinguishes_solid_blocks_and_hidden_headers() {
    let sb = Sandbox::new("properties-seven");
    let dir = sb.0.join("docs");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("a"), b"one").unwrap();
    fs::write(dir.join("b"), b"two").unwrap();
    fs::write(dir.join("empty"), b"").unwrap();
    let options = CompressOptions {
        cancel: &AtomicBool::new(false),
        progress: &|_| {},
        local_time: &fixed_local_time,
    };
    for (solid, password, hidden) in [
        (false, "", false),
        (true, "test", false),
        (true, "test", true),
    ] {
        let path = sb.0.join(format!("{solid}-{hidden}.7z"));
        let mut config = Compression::new(Container::SevenZip);
        config.method = Method::Lz4;
        config.solid = solid;
        config.password = password.into();
        config.encrypt_names = hidden;
        compress_with(std::slice::from_ref(&dir), &path, &options, &config).unwrap();
        let props = archive_properties(&path).unwrap();
        assert_eq!(props.format, "7z");
        assert_eq!(props.encrypted, Some(!password.is_empty()));
        assert!(props.dictionary_sizes.is_empty());
        if hidden {
            assert!(props.methods.is_empty());
            assert_eq!(props.blocks, None);
            assert_eq!((props.files, props.folders), (None, None));
            assert_eq!(props.unpacked_size, None);
            assert_eq!(props.solid, None);
        } else {
            assert_eq!(props.methods, ["LZ4"]);
            assert_eq!(props.blocks, Some(if solid { 1 } else { 2 }));
            assert_eq!((props.files, props.folders), (Some(3), Some(1)));
            assert_eq!(props.unpacked_size, Some(6));
            assert_eq!(props.solid, Some(solid));
        }
    }
}

#[test]
fn seven_zip_reads_each_blocks_dictionary_and_filters_without_duplicates() {
    use sevenz_rust2::encoder_options::{Lzma2Options, LzmaOptions};
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderMethod};

    let sb = Sandbox::new("properties-seven-codecs");
    let path = sb.0.join("mixed.7z");
    let mut writer = ArchiveWriter::create(&path).unwrap();
    let mut lzma = LzmaOptions::from_level(1);
    lzma.set_dictionary_size(5 * 1024 * 1024);
    writer.set_content_methods(vec![lzma.into(), EncoderMethod::BCJ_X86_FILTER.into()]);
    writer
        .push_archive_entry(ArchiveEntry::new_file("first"), Some(&b"one"[..]))
        .unwrap();
    for (name, mib) in [("a", 3), ("b", 2), ("c", 3)] {
        let mut lzma2 = Lzma2Options::from_level(1);
        lzma2.set_dictionary_size(mib * 1024 * 1024);
        writer.set_content_methods(vec![lzma2.into()]);
        writer
            .push_archive_entry(ArchiveEntry::new_file(name), Some(&b"two"[..]))
            .unwrap();
    }
    writer.finish().unwrap();
    let props = archive_properties(&path).unwrap();
    assert_eq!(props.blocks, Some(4));
    assert_eq!(props.methods, ["LZMA", "BCJ_X86", "LZMA2"]);
    assert_eq!(
        props.dictionary_sizes,
        [5, 3, 2].map(|mib| mib * 1024 * 1024)
    );
}

#[cfg(windows)]
#[test]
fn rar_totals_require_a_complete_archive_but_not_checksums() {
    use super::super::rar_sums::build;
    let sb = Sandbox::new("properties-rar");
    let path = sb.0.join("sample.rar");
    let entries = [build::file("a.txt", b"hello", None)];
    fs::write(&path, build::archive(false, &entries)).unwrap();
    let props = archive_properties(&path).unwrap();
    assert_eq!(props.format, "RAR");
    assert_eq!(props.methods, ["Store"]);
    assert_eq!((props.files, props.folders), (Some(1), Some(0)));
    assert_eq!(props.unpacked_size, Some(5));
    assert_eq!(props.solid, Some(false));
    assert!(props.dictionary_sizes.is_empty());
    fs::write(&path, build::archive(true, &entries)).unwrap();
    let partial = archive_properties(&path).unwrap();
    assert_eq!(partial.unpacked_size, None);
    assert_eq!(partial.files, None);
}

#[cfg(windows)]
#[test]
fn rar5_dictionary_requires_a_known_algorithm_and_complete_headers() {
    use super::super::rar_sums::build;
    let sb = Sandbox::new("properties-rar-codecs");
    let path = sb.0.join("sample.rar");
    // Compression info 0x1480: method 1, dictionary exponent 5, algorithm 0.
    let entry = |name, lo, hi| build::block(2, 0, &[0, 5, 0, lo, hi, 0, 1, name], &[], &[]);
    let entries = [
        entry(b'a', 0x80, 0x29),
        entry(b'b', 0x80, 0x29),
        entry(b'c', 0x81, 0x31),
    ];
    fs::write(&path, build::archive(false, &entries)).unwrap();
    let props = archive_properties(&path).unwrap();
    assert_eq!(props.methods, ["RAR5"]);
    assert_eq!(props.dictionary_sizes, [4 * 1024 * 1024]);
    fs::write(&path, build::archive(true, &entries)).unwrap();
    assert!(
        archive_properties(&path)
            .unwrap()
            .dictionary_sizes
            .is_empty()
    );
}

#[test]
fn plain_tar_seeks_over_data_but_compressed_tar_is_not_streamed() {
    let sb = Sandbox::new("properties-tar");
    let path = sb.0.join("docs.tar");
    let entries = [("docs/", &b""[..]), ("docs/file", &b"content"[..])];
    tree::write_tar(File::create(&path).unwrap(), &entries);
    let props = archive_properties(&path).unwrap();
    assert_eq!(props.format, "tar");
    assert_eq!((props.files, props.folders), (Some(1), Some(1)));
    assert_eq!(props.unpacked_size, Some(7));

    tree::write_tar_gz(&path, &entries);
    let props = archive_properties(&path).unwrap();
    assert_eq!(props.format, "tar.gz");
    assert_eq!(props.methods, ["gzip"]);
    assert_eq!((props.files, props.folders), (None, None));
    assert_eq!(props.unpacked_size, None);
}
