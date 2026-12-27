// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Native 7z creation. Only small independent blocks are prepared in memory. A large
//! file streams straight into the archive, with LZMA2 doing its own chunking.

use super::{Adding, ArchiveError, CompressOptions, Compression, Entry, ExtractProgress, Method};
use parking_lot::Mutex;
use sevenz_rust2::encoder_options::{
    AesEncoderOptions, Bzip2Options, DeflateOptions, EncoderOptions, Lz4Options, Lzma2Options,
    LzmaOptions, PpmdOptions, ZstandardOptions,
};
use sevenz_rust2::{
    ArchiveEntry, ArchiveWriter, EncoderConfiguration, EncoderMethod, NtTime, Password,
    SourceReader, prepare_block,
};
use std::cell::LazyCell;
use std::fs::File;
use std::io::{self, BufWriter, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

const MIB: u32 = 1024 * 1024;
const BLOCK_MIB: usize = 8;
const BLOCK_BYTES: u64 = BLOCK_MIB as u64 * MIB as u64;
// Open the files before starting a block, so an open failure can still skip the entry.
const BLOCK_ENTRIES: usize = 32;
const MAX_WORKERS: usize = 8;
const WORKER_BUDGET_MIB: usize = 512;

struct Plan {
    codec: EncoderConfiguration,
    multi: Option<(u64, EncoderConfiguration)>,
    aes: Option<AesEncoderOptions>,
    workers: usize,
}

impl Plan {
    fn new(config: &Compression) -> Result<Self, ArchiveError> {
        let level = u32::from(config.level);
        let preset = EncoderOptions::Lzma2(Lzma2Options::from_level(level)).get_lzma_dict_size();
        let mut dict = config.dictionary_mib.map_or(preset, |mib| mib * MIB);
        if config.method == Method::Lzma2 {
            // LZMA2 can only signal 2^n or 1.5 × 2^n. Never advertise a smaller
            // dictionary than the encoder uses, even for a custom MiB value.
            dict = dict.next_multiple_of(dict.next_power_of_two() / 4);
        }
        let codec = match config.method {
            Method::Lzma2 => {
                let mut options = Lzma2Options::from_level(level);
                options.set_dictionary_size(dict);
                options.into()
            }
            Method::Lzma => {
                let mut options = LzmaOptions::from_level(level);
                options.set_dictionary_size(dict);
                options.into()
            }
            Method::Zstd => ZstandardOptions::from_level(level).into(),
            Method::Lz4 => Lz4Options::default().into(),
            Method::Deflate => DeflateOptions::from_level(level).into(),
            Method::Bzip2 => Bzip2Options::from_level(level).into(),
            Method::Ppmd => PpmdOptions::from_level(level).into(),
            Method::Store => EncoderMethod::COPY.into(),
            Method::Auto | Method::Xz => {
                return Err(ArchiveError::UnsupportedMethod {
                    method: format!("{:?}", config.method),
                });
            }
        };
        // Conservative MiB per encoder, in addition to the prepared output. LZMA's
        // binary tree and match tables cost many times the dictionary. High Zstd
        // levels and large dictionaries can use the entire budget on one encoder.
        let memory = match config.method {
            Method::Lzma | Method::Lzma2 => 12 * (dict / MIB) as usize + 8,
            Method::Ppmd => 1 << (level - 1),
            Method::Zstd if level > 18 => WORKER_BUDGET_MIB,
            Method::Zstd if level > 12 => 192,
            Method::Zstd => 64,
            _ => 16,
        };
        let workers = config
            .threads
            .clamp(1, MAX_WORKERS)
            .min((WORKER_BUDGET_MIB / (memory + 3 * BLOCK_MIB)).max(1));

        // from_level_mt clamps the chunk to the preset *before* the dictionary
        // override. Include the producer, queued chunks and output waiting its turn.
        let chunk_mib = (preset.max(dict) / MIB).max(4);
        let threads = workers.min(WORKER_BUDGET_MIB / (memory + 5 * chunk_mib as usize));
        let multi = (config.method == Method::Lzma2 && threads > 1).then(|| {
            let chunk = u64::from(chunk_mib * MIB);
            let mut options = Lzma2Options::from_level_mt(level, threads as u32, chunk);
            options.set_dictionary_size(dict);
            (chunk, options.into())
        });
        let aes = (!config.password.is_empty()).then(|| {
            let mut options = AesEncoderOptions::new(Password::from(config.password.as_str()));
            // Use 7-Zip's standard work factor rather than the library's low default.
            options.num_cycles_power = 19;
            options
        });
        Ok(Self {
            codec,
            multi,
            aes,
            workers,
        })
    }

    fn methods(&self, bytes: u64) -> Vec<EncoderConfiguration> {
        let mut methods = Vec::with_capacity(2);
        if let Some(aes) = &self.aes {
            // One salt per archive lets the library cache the derived key. Use a fresh
            // random IV for each independent stream, including the header.
            let mut options = AesEncoderOptions::new(aes.password.clone());
            options.salt = aes.salt;
            options.num_cycles_power = aes.num_cycles_power;
            methods.push(options.into());
        }
        let codec = match &self.multi {
            Some((chunk, codec)) if bytes > *chunk => codec,
            _ => &self.codec,
        };
        methods.push(codec.clone());
        methods
    }
}

struct Shared<'a> {
    opts: &'a CompressOptions<'a>,
    progress: Mutex<ExtractProgress>,
}

struct Input<'a> {
    source: Option<(&'a Path, File)>,
    remaining: u64,
    shared: &'a Shared<'a>,
}

impl Read for Input<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let Some((path, file)) = &mut self.source else {
            return Ok(0);
        };
        if buf.is_empty() {
            return Ok(0);
        }
        if self.shared.opts.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other("cancelled"));
        }
        let failed = |source| {
            io::Error::other(ArchiveError::ReadSource {
                path: path.to_path_buf(),
                source,
            })
        };
        let n = file.read(buf).map_err(failed)?;
        // The size collected during the walk bounds prepare_block's memory even if
        // another process appends to the file while we read it.
        if n as u64 > self.remaining || (n == 0 && self.remaining != 0) {
            return Err(failed(io::Error::other(
                "file size changed during compression",
            )));
        }
        self.remaining -= n as u64;
        let mut progress = self.shared.progress.lock();
        progress.done += n as u64;
        if n == 0 {
            progress.files += 1;
        }
        // The encoder reads only 4 KiB at a time. Coalesce notifications, but
        // always report the last bytes of each file, in order under the lock.
        if n == 0 || progress.done % (256 * 1024) < n as u64 {
            (self.shared.opts.progress)(*progress);
        }
        drop(progress);
        Ok(n)
    }
}

struct Block<'a> {
    entries: Vec<ArchiveEntry>,
    readers: Vec<SourceReader<Input<'a>>>,
    bytes: u64,
}

impl<'a> Block<'a> {
    fn take(
        remaining: &mut &'a [Entry],
        solid: bool,
        shared: &'a Shared<'a>,
        skipped: &mut Vec<PathBuf>,
        dirs: &mut u64,
    ) -> Option<Self> {
        let mut entries = Vec::new();
        let mut readers = Vec::new();
        let mut bytes = 0;
        while let Some((entry, rest)) = remaining.split_first() {
            if shared.opts.cancel.load(Ordering::Relaxed) {
                return None;
            }
            let (name, modified, size, source) = match entry {
                Entry::Dir { name, modified } => {
                    *dirs += 1;
                    (name.trim_end_matches('/'), modified, 0, None)
                }
                Entry::File {
                    path,
                    name,
                    modified,
                    size,
                } => {
                    if bytes > 0 && *size > BLOCK_BYTES - bytes {
                        break;
                    }
                    let Ok(file) = File::open(path) else {
                        skipped.push(path.clone());
                        *remaining = rest;
                        continue;
                    };
                    (name.as_str(), modified, *size, Some((path.as_path(), file)))
                }
            };
            *remaining = rest;
            let time = modified.and_then(|t| NtTime::try_from(t).ok());
            entries.push(ArchiveEntry {
                name: name.to_owned(),
                has_stream: size != 0,
                is_directory: source.is_none(),
                has_last_modified_date: time.is_some(),
                last_modified_date: time.unwrap_or_default(),
                ..ArchiveEntry::default()
            });
            readers.push(SourceReader::new(Input {
                source,
                remaining: size,
                shared,
            }));
            bytes += size;
            if entries.len() == BLOCK_ENTRIES || bytes >= BLOCK_BYTES || (!solid && bytes > 0) {
                break;
            }
        }
        (!entries.is_empty()).then_some(Self {
            entries,
            readers,
            bytes,
        })
    }

    fn small(&self) -> bool {
        (1..=BLOCK_BYTES).contains(&self.bytes)
    }
}

fn encode_error(error: sevenz_rust2::Error) -> ArchiveError {
    let source = match error {
        sevenz_rust2::Error::Io(source, _) => match source.downcast::<ArchiveError>() {
            Ok(error) => return error,
            Err(source) => source,
        },
        other => io::Error::other(other),
    };
    ArchiveError::WriteZip { source }
}

pub(super) fn write(
    to: File,
    entries: &[Entry],
    adding: &mut Adding<'_>,
    config: &Compression,
) -> Result<bool, ArchiveError> {
    let plan = Plan::new(config)?;
    let shared = Shared {
        opts: adding.opts,
        progress: Mutex::new(adding.progress),
    };
    let mut remaining = entries;
    let blocks = std::iter::from_fn(|| {
        Block::take(
            &mut remaining,
            config.solid,
            &shared,
            &mut adding.skipped,
            &mut adding.dirs,
        )
    });
    let result = write_blocks(to, blocks, config, &plan, &shared);
    adding.progress = shared.progress.into_inner();
    if adding.cancelled() {
        return Ok(false);
    }
    result.map(|()| true).map_err(encode_error)
}

fn write_blocks<'a>(
    to: File,
    blocks: impl Iterator<Item = Block<'a>>,
    config: &Compression,
    plan: &Plan,
    shared: &Shared<'_>,
) -> Result<(), sevenz_rust2::Error> {
    let mut writer = ArchiveWriter::new(BufWriter::new(to))?;
    let pool = LazyCell::new(|| {
        rayon_core::ThreadPoolBuilder::new()
            .num_threads(plan.workers)
            .build()
            .ok()
    });
    let mut blocks = blocks.peekable();
    while let Some(block) = blocks.next() {
        if shared.opts.cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        if block.bytes == 0 {
            // 7z represents empty files and directories without a pack stream.
            for (entry, mut reader) in block.entries.into_iter().zip(block.readers) {
                io::copy(&mut reader, &mut io::sink())?;
                writer.push_archive_entry(entry, None::<io::Empty>)?;
            }
        } else if plan.workers > 1
            && block.small()
            && blocks.peek().is_some_and(Block::small)
            && let Some(pool) = pool.as_ref()
        {
            // At most one prepared output per worker. Append only in input order.
            let mut batch = vec![block];
            while batch.len() < plan.workers
                && let Some(next) = blocks.next_if(Block::small)
            {
                batch.push(next);
            }
            let mut results = Vec::with_capacity(batch.len());
            results.resize_with(batch.len(), || None);
            pool.scope(|scope| {
                for (slot, block) in results.iter_mut().zip(batch) {
                    scope.spawn(move |_| {
                        let methods = Arc::new(plan.methods(0));
                        *slot = Some(prepare_block(methods, block.entries, block.readers));
                    });
                }
            });
            for result in results {
                let prepared = result.ok_or_else(|| io::Error::other("missing prepared block"))?;
                writer.push_prepared_block(prepared?)?;
            }
        } else {
            writer.set_content_methods(plan.methods(block.bytes));
            writer.push_archive_entries(block.entries, block.readers)?;
        }
    }
    if !shared.opts.cancel.load(Ordering::Relaxed) {
        writer.set_encrypt_header(config.encrypt_names);
        writer.set_content_methods(plan.methods(0));
        writer.finish()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{Container, total_size};
    use super::*;
    use sevenz_rust2::ArchiveReader;
    use std::fs;
    use std::sync::atomic::AtomicBool;
    use std::time::UNIX_EPOCH;

    fn input(dir: &Path, name: &str, data: &[u8]) -> Entry {
        let path = dir.join(name);
        fs::write(&path, data).unwrap();
        Entry::File {
            path,
            name: name.into(),
            size: data.len() as u64,
            modified: Some(UNIX_EPOCH),
        }
    }

    fn roundtrip(path: &Path, entries: &[Entry], config: &Compression) -> ArchiveReader<File> {
        let opts = CompressOptions {
            cancel: &AtomicBool::new(false),
            progress: &|p| assert!(p.done <= p.total),
            local_time: &|_| None,
        };
        let mut adding = Adding::new(total_size(entries), &opts);
        assert!(write(File::create(path).unwrap(), entries, &mut adding, config).unwrap());
        assert_eq!(adding.progress.done, adding.progress.total);
        assert_eq!(adding.progress.files + adding.dirs, entries.len() as u64);
        let open = |password| ArchiveReader::new(File::open(path).unwrap(), password);
        if !config.password.is_empty() {
            assert_eq!(open(Password::empty()).is_err(), config.encrypt_names);
        }
        open(Password::from(config.password.as_str())).unwrap()
    }

    #[test]
    fn codecs_roundtrip_encrypted_solid_with_empty_members() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.7z");
        let first = b"first file".repeat(4097);
        let entries = [
            input(dir.path(), "first", &first),
            Entry::Dir {
                name: "folder/".into(),
                modified: None,
            },
            input(dir.path(), "empty", b""),
            input(dir.path(), "last", b"another file"),
        ];
        for (method, expected) in [
            (Method::Lzma2, EncoderMethod::LZMA2),
            (Method::Lzma, EncoderMethod::LZMA),
            (Method::Zstd, EncoderMethod::ZSTD),
            (Method::Lz4, EncoderMethod::LZ4),
            (Method::Bzip2, EncoderMethod::BZIP2),
            (Method::Deflate, EncoderMethod::DEFLATE),
            (Method::Ppmd, EncoderMethod::PPMD),
            (Method::Store, EncoderMethod::COPY),
        ] {
            let mut config = Compression::new(Container::SevenZip);
            config.method = method;
            config.solid = true;
            config.dictionary_mib = Some(1);
            config.level = 2;
            config.password = "test-密碼".into();
            let mut reader = roundtrip(&path, &entries, &config);
            let archive = reader.archive();
            assert_eq!(archive.blocks.len(), 1);
            assert_eq!(
                archive.blocks[0].coders[1].encoder_method_id(),
                expected.id()
            );
            assert!(archive.is_file_encrypted(0));
            assert_eq!(archive.files[0].last_modified_date, NtTime::UNIX_EPOCH);
            assert!(archive.files[1].is_directory);
            assert!(!archive.files[2].has_stream);
            assert_eq!(reader.read_file("first").unwrap(), first, "{method:?}");
            assert_eq!(
                reader.read_file("last").unwrap(),
                b"another file",
                "{method:?}"
            );
        }
    }

    #[test]
    fn parallel_blocks_keep_order_and_distinct_ivs_with_public_names() {
        let dir = tempfile::tempdir().unwrap();
        let entries = [
            input(dir.path(), "a", b"one"),
            input(dir.path(), "b", b"two"),
            input(dir.path(), "c", b""),
        ];
        let mut config = Compression::new(Container::SevenZip);
        config.threads = 2;
        assert!(!config.solid, "7z defaults to independently readable files");
        assert!(
            config.encrypt_names,
            "passwords still protect file names by default"
        );
        config.encrypt_names = false;
        config.password = "test".into();
        config.dictionary_mib = Some(1);
        let mut reader = roundtrip(&dir.path().join("out.7z"), &entries, &config);
        let blocks = &reader.archive().blocks;
        assert_eq!(blocks.len(), 2);
        assert_ne!(
            blocks[0].coders[0].properties(),
            blocks[1].coders[0].properties()
        );
        assert_eq!(reader.archive().files[0].name, "a");
        assert_eq!(reader.read_file("b").unwrap(), b"two");
        assert!(reader.read_file("c").unwrap().is_empty());
    }

    #[test]
    fn large_lzma2_stream_uses_bounded_workers_and_requested_dictionary() {
        let dir = tempfile::tempdir().unwrap();
        let data = vec![42; BLOCK_BYTES as usize + 1];
        let entries = [input(dir.path(), "large", &data)];
        let mut config = Compression::new(Container::SevenZip);
        config.level = 1;
        config.threads = 2;
        config.dictionary_mib = Some(1);
        assert!(Plan::new(&config).unwrap().multi.is_some());
        let mut reader = roundtrip(&dir.path().join("out.7z"), &entries, &config);
        assert_eq!(reader.archive().blocks[0].coders[0].properties(), &[16]);
        assert_eq!(reader.read_file("large").unwrap(), data);
        config.dictionary_mib = Some(64);
        config.threads = usize::MAX;
        let plan = Plan::new(&config).unwrap();
        assert_eq!(plan.workers, 1);
        assert!(plan.multi.is_none());
    }

    #[test]
    fn skip_unopenable_files_but_do_not_pack_a_growing_source() {
        let dir = tempfile::tempdir().unwrap();
        let entries = [
            input(dir.path(), "gone", b"gone"),
            input(dir.path(), "changed", b"short"),
            input(dir.path(), "other", b"another file"),
        ];
        let gone = dir.path().join("gone");
        let changed = dir.path().join("changed");
        fs::remove_file(&gone).unwrap();
        fs::write(&changed, b"larger than originally listed").unwrap();
        let opts = CompressOptions {
            cancel: &AtomicBool::new(false),
            progress: &|_| {},
            local_time: &|_| None,
        };
        let mut adding = Adding::new(total_size(&entries), &opts);
        let mut config = Compression::new(Container::SevenZip);
        config.method = Method::Store;
        config.threads = 2;
        config.solid = false;
        let out = tempfile::tempfile().unwrap();
        let result = write(out, &entries, &mut adding, &config);
        assert!(matches!(result, Err(ArchiveError::ReadSource { path, .. }) if path == changed));
        assert_eq!(adding.skipped, [gone]);
    }
}
