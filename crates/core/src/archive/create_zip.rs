// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! ZIP creation. The writer and its helpers each take a stripe of the input. Only the
//! writer touches the destination or reports progress, always in the original order.

use super::{
    Adding, ArchiveError, CompressOptions, Compression, Entry, Method, SAMPLE_LEN, compresses_well,
    is_precompressed, samples_well, with_time,
};
use std::fs::File;
use std::io::{BufWriter, Cursor, Read, Write};
use std::path::Path;
use std::sync::atomic::Ordering;
use zip::write::{PreparedZipFile, SimpleFileOptions};
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

/// Only these files may be held in memory. A helper can have one finished result in
/// its channel and be preparing the next one. Bigger files always stream to disk.
const BUFFERED: u64 = 2 * 1024 * 1024;

/// Budget for concurrent encoders, in MiB. A single encoder can still cost more:
/// XZ 9 and Zstd 22 in particular must run alone. Include the input buffer, pending
/// output and room for incompressible data in addition to the codec's working set.
fn workers(config: &Compression, entries: &[Entry]) -> usize {
    let level = config.level;
    let codec_mib = match config.method {
        Method::Ppmd => 1 << (level.clamp(1, 9) - 1),
        Method::Xz => match level {
            1..=3 => 48,
            4..=6 => 112,
            7 => 208,
            _ => 800,
        },
        Method::Zstd => match level {
            1..=9 => 24,
            10..=15 => 80,
            16..=19 => 144,
            _ => 896,
        },
        _ => 8,
    };
    let limit = config.threads.min(16).min(384 / (codec_mib + 16));
    entries
        .iter()
        .filter(|e| buffered(e))
        .take(limit)
        .count()
        .max(1)
}

fn buffered(entry: &Entry) -> bool {
    matches!(entry, Entry::File { size, .. } if *size <= BUFFERED)
}

fn zip_error(source: zip::result::ZipError) -> ArchiveError {
    ArchiveError::Zip { source }
}

fn options(
    config: &Compression,
    name: &str,
    sample_worth_deflating: impl FnOnce() -> bool,
) -> Result<SimpleFileOptions, ArchiveError> {
    let method = match config.method {
        Method::Auto if is_precompressed(name) || !sample_worth_deflating() => {
            CompressionMethod::Stored
        }
        Method::Auto | Method::Deflate => CompressionMethod::Deflated,
        Method::Store => CompressionMethod::Stored,
        Method::Bzip2 => CompressionMethod::Bzip2,
        Method::Xz => CompressionMethod::Xz,
        Method::Ppmd => CompressionMethod::Ppmd,
        Method::Zstd => CompressionMethod::Zstd,
        _ => {
            return Err(ArchiveError::UnsupportedMethod {
                method: format!("{:?}", config.method),
            });
        }
    };
    // zip rejects a level on a Stored entry, even when Auto chose it.
    let level = (method != CompressionMethod::Stored).then_some(i64::from(config.level));
    Ok(Adding::options()
        .compression_method(method)
        .compression_level(level))
}

enum Prepared {
    Plain(PreparedZipFile),
    // ZipFileBuilder cannot encrypt. Merge a one-entry archive without decrypting it.
    Encrypted(ZipArchive<Cursor<Vec<u8>>>, u64),
    // Reopen on the writer if the file grew past the limit or couldn't be opened.
    Stream,
}

fn prepare(
    entry: &Entry,
    buf: &mut Vec<u8>,
    opts: &CompressOptions<'_>,
    config: &Compression,
) -> Result<Prepared, ArchiveError> {
    let Entry::File {
        path,
        name,
        modified,
        ..
    } = entry
    else {
        return Ok(Prepared::Stream);
    };
    let Ok(file) = File::open(path) else {
        return Ok(Prepared::Stream);
    };
    buf.clear();
    file.take(BUFFERED + 1)
        .read_to_end(buf)
        .map_err(|source| ArchiveError::ReadSource {
            path: path.clone(),
            source,
        })?;
    let len = buf.len() as u64;
    if len > BUFFERED || opts.cancel.load(Ordering::Relaxed) {
        return Ok(Prepared::Stream);
    }
    let options = options(config, name, || {
        buf.len() < SAMPLE_LEN || compresses_well(&buf[..SAMPLE_LEN])
    })?;
    let options = with_time(options, *modified, opts);
    if config.password.is_empty() {
        let file = PreparedZipFile::from_data(name, options, buf).map_err(zip_error)?;
        Ok(Prepared::Plain(file))
    } else {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(
            name,
            options.with_aes_encryption(AesMode::Aes256, &config.password),
        )
        .map_err(zip_error)?;
        zip.write_all(buf)
            .map_err(|source| ArchiveError::WriteZip { source })?;
        Ok(Prepared::Encrypted(
            zip.finish_into_readable().map_err(zip_error)?,
            len,
        ))
    }
}

fn stream(
    zip: &mut ZipWriter<BufWriter<File>>,
    entry: &Entry,
    adding: &mut Adding<'_>,
    config: &Compression,
) -> Result<bool, ArchiveError> {
    let Entry::File {
        path,
        name,
        size,
        modified,
    } = entry
    else {
        return adding.add(zip, std::slice::from_ref(entry));
    };
    let Ok(mut file) = File::open(path) else {
        adding.skipped.push(path.clone());
        return Ok(true);
    };
    let options = options(config, name, || {
        *size < SAMPLE_LEN as u64 || samples_well(&mut file, &mut adding.buf)
    })?
    .large_file(*size >= u64::from(u32::MAX));
    let options = with_time(options, *modified, adding.opts);
    let options = if config.password.is_empty() {
        options
    } else {
        options.with_aes_encryption(AesMode::Aes256, &config.password)
    };
    zip.start_file(name, options).map_err(zip_error)?;
    adding.copy_file(zip, path, file)
}

impl Adding<'_> {
    /// Copy the contents of an already started entry, checking cancellation per buffer.
    pub(super) fn copy_file(
        &mut self,
        zip: &mut impl Write,
        path: &Path,
        mut file: File,
    ) -> Result<bool, ArchiveError> {
        loop {
            if self.cancelled() {
                return Ok(false);
            }
            let n = file
                .read(&mut self.buf)
                .map_err(|source| ArchiveError::ReadSource {
                    path: path.to_path_buf(),
                    source,
                })?;
            if n == 0 {
                break;
            }
            zip.write_all(&self.buf[..n])
                .map_err(|source| ArchiveError::WriteZip { source })?;
            self.progress.done += n as u64;
            (self.opts.progress)(self.progress);
        }
        self.progress.files += 1;
        Ok(true)
    }
}

/// Returns false on cancellation. Dropping the receivers before joining the helpers
/// releases even a helper blocked sending a result when the writer stops early.
pub(super) fn write(
    to: File,
    entries: &[Entry],
    adding: &mut Adding<'_>,
    config: &Compression,
) -> Result<bool, ArchiveError> {
    let mut zip = ZipWriter::new(BufWriter::new(to));
    let count = workers(config, entries);
    let opts = adding.opts;
    std::thread::scope(|scope| {
        let mut stripes = Vec::with_capacity(count);
        stripes.push(None); // The writer also compresses its share directly.
        for i in 1..count {
            let (tx, rx) = flume::bounded(1);
            let run = move || {
                let mut buf = Vec::new();
                for entry in entries
                    .iter()
                    .filter(|e| buffered(e))
                    .skip(i)
                    .step_by(count)
                {
                    if opts.cancel.load(Ordering::Relaxed) || tx.is_disconnected() {
                        break;
                    }
                    if tx.send(prepare(entry, &mut buf, opts, config)).is_err() {
                        break;
                    }
                }
            };
            let spawned = std::thread::Builder::new()
                .name("zip".into())
                .spawn_scoped(scope, run);
            stripes.push(spawned.ok().map(|_| rx));
        }
        // Rotate only for eligible files, so alternating folders and files still
        // give every thread a share of the work.
        let mut next = stripes.iter().cycle();
        for entry in entries {
            if adding.cancelled() {
                return Ok(false);
            }
            let prepared = if buffered(entry)
                && let Some(Some(rx)) = next.next()
            {
                rx.recv().unwrap_or(Ok(Prepared::Stream))?
            } else {
                Prepared::Stream
            };
            if adding.cancelled() {
                return Ok(false);
            }
            let bytes = match prepared {
                Prepared::Plain(file) => {
                    let len = file.uncompressed_size();
                    zip.add_prepared_file(file).map_err(zip_error)?;
                    len
                }
                Prepared::Encrypted(archive, len) => {
                    zip.merge_archive(archive).map_err(zip_error)?;
                    len
                }
                Prepared::Stream => {
                    if !stream(&mut zip, entry, adding, config)? {
                        return Ok(false);
                    }
                    continue;
                }
            };
            adding.progress.done += bytes;
            adding.progress.files += 1;
            (opts.progress)(adding.progress);
        }
        if adding.cancelled() {
            return Ok(false);
        }
        let mut out = zip.finish().map_err(zip_error)?;
        out.flush()
            .map_err(|source| ArchiveError::WriteZip { source })?;
        Ok(!adding.cancelled())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::{Container, total_size};
    use std::sync::atomic::{AtomicBool, AtomicU64};
    use std::time::SystemTime;

    fn file(path: &Path, name: &str, size: u64) -> Entry {
        Entry::File {
            path: path.to_path_buf(),
            name: name.to_owned(),
            size,
            modified: Some(SystemTime::UNIX_EPOCH),
        }
    }

    #[test]
    fn parallel_files_keep_method_password_dates_and_order() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("input");
        let data = b"a compressed file with a predictable timestamp";
        std::fs::write(&src, data).unwrap();
        let entries = [
            Entry::Dir {
                name: "d/".into(),
                modified: None,
            },
            file(&src, "d/a.png", data.len() as u64),
            file(&src, "d/b.png", data.len() as u64),
            file(&src, "d/c.txt", data.len() as u64),
            file(&src, "d/d.txt", data.len() as u64),
        ];
        let mut config = Compression::new(Container::Zip);
        config.threads = 2;
        config.level = 1;
        let cancel = AtomicBool::new(false);
        for (method, expected) in [
            (Method::Auto, CompressionMethod::Deflated),
            (Method::Store, CompressionMethod::Stored),
            (Method::Deflate, CompressionMethod::Deflated),
            (Method::Bzip2, CompressionMethod::Bzip2),
            (Method::Xz, CompressionMethod::Xz),
            (Method::Ppmd, CompressionMethod::Ppmd),
            (Method::Zstd, CompressionMethod::Zstd),
        ] {
            config.method = method;
            for password in ["", "密碼"] {
                config.password = password.into();
                let done = AtomicU64::new(0);
                let opts = CompressOptions {
                    cancel: &cancel,
                    progress: &|p| assert!(done.swap(p.done, Ordering::Relaxed) <= p.done),
                    local_time: &|_| Some([2024, 2, 3, 4, 5, 6]),
                };
                let mut adding = Adding::new(total_size(&entries), &opts);
                let out = dir.path().join("result.zip");
                assert!(
                    write(File::create(&out).unwrap(), &entries, &mut adding, &config).unwrap()
                );
                assert_eq!((adding.dirs, adding.progress.files), (1, 4));
                assert_eq!(done.load(Ordering::Relaxed), total_size(&entries));
                let mut zip = ZipArchive::new(File::open(out).unwrap()).unwrap();
                assert_eq!(zip.len(), entries.len());
                assert!(zip.by_index(0).unwrap().is_dir());
                for (i, entry) in entries.iter().enumerate().skip(1) {
                    let Entry::File { name, .. } = entry else {
                        continue;
                    };
                    let mut member = if password.is_empty() {
                        zip.by_index(i).unwrap()
                    } else {
                        zip.by_index_decrypt(i, password.as_bytes()).unwrap()
                    };
                    assert_eq!(member.name().unwrap(), name.as_str());
                    assert_eq!(member.encrypted(), !password.is_empty());
                    assert_eq!(member.last_modified().unwrap().year(), 2024);
                    let stored = method == Method::Auto && matches!(i, 1 | 2);
                    assert_eq!(
                        member.compression(),
                        if stored {
                            CompressionMethod::Stored
                        } else {
                            expected
                        }
                    );
                    let mut bytes = Vec::new();
                    member.read_to_end(&mut bytes).unwrap();
                    assert_eq!(bytes, data);
                }
            }
        }
    }

    #[test]
    fn cancellation_stops_stream_and_waiting_helpers() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("input");
        File::create(&src).unwrap().set_len(BUFFERED + 1).unwrap();
        let mut entries = vec![file(&src, "large", BUFFERED + 1)];
        let small = dir.path().join("small");
        std::fs::write(&small, b"x").unwrap();
        entries.extend((0..20).map(|i| file(&small, &i.to_string(), 1)));
        let mut config = Compression::new(Container::Zip);
        config.threads = 3;
        assert_eq!(workers(&config, &entries), 3);
        let cancel = AtomicBool::new(false);
        let opts = CompressOptions {
            cancel: &cancel,
            progress: &|_| cancel.store(true, Ordering::Relaxed),
            local_time: &|_| None,
        };
        let mut adding = Adding::new(total_size(&entries), &opts);
        assert!(
            !write(
                tempfile::tempfile().unwrap(),
                &entries,
                &mut adding,
                &config
            )
            .unwrap()
        );
        assert!((1..BUFFERED).contains(&adding.progress.done));
        assert_eq!(adding.progress.files, 0);
        for method in [Method::Ppmd, Method::Xz, Method::Zstd] {
            config.method = method;
            config.level = method.max_level();
            assert_eq!(workers(&config, &entries), 1);
        }
    }
}
