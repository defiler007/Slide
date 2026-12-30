// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! One program for all reports: a further start hands its files to the program that runs.
//!
//! That one holds a lock in the settings folder, which the system releases however it ends, and
//! writes beside it on which port of this computer it listens. Whatever goes wrong when files are
//! handed over, the further start opens them itself, so none is lost.

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const LOCK: &str = "running.lock";
const PLACE: &str = "running.json";

/// What it says first, so that no file is sent to another program.
const GREETING: &str = "slide-reports 1";
const TAKEN: &str = "taken";

/// How long it may take to say that.
const PATIENCE: Duration = Duration::from_secs(1);
/// How long the window may take for the files, when it does something else.
const BUSY: Duration = Duration::from_secs(2);
/// How long it may take before there is a window, as when several files are opened at once.
const STARTING: Duration = Duration::from_secs(20);

/// More than any command line can be.
const LIMIT: u64 = 1 << 20;

/// The files of a further start. Who takes them out has them: the window, or the thread that
/// waited too long for it.
struct Handed {
    files: Arc<Mutex<Option<Vec<String>>>>,
    done: Sender<()>,
}

fn take(files: &Mutex<Option<Vec<String>>>) -> Option<Vec<String>> {
    files.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// That this is the program that further starts hand their files to.
pub(crate) struct Running {
    handed: Receiver<Handed>,
    has_window: Arc<AtomicBool>,
    place: PathBuf,
    /// Held until all else is gone.
    _lock: File,
}

impl Running {
    /// Becomes that program, if there is none yet with this settings folder. `wake` has the window
    /// look for files.
    pub(crate) fn new(
        dir: &Path,
        wake: impl Fn() + Clone + Send + 'static,
    ) -> io::Result<Option<Self>> {
        std::fs::create_dir_all(dir)?;
        let lock = File::create(dir.join(LOCK))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(why)) => return Err(why),
        }
        let place = dir.join(PLACE);
        // That of one that crashed.
        let _ = std::fs::remove_file(&place);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let mut token = [0; 16];
        getrandom::fill(&mut token).map_err(|why| io::Error::other(why.to_string()))?;
        let token = format!("{:032x}", u128::from_le_bytes(token));
        let told = json!({"port": listener.local_addr()?.port(), "token": token});
        only_mine(&place)?.write_all(told.to_string().as_bytes())?;

        let (sender, handed) = mpsc::channel();
        let has_window = Arc::new(AtomicBool::new(false));
        let running = Self {
            handed,
            has_window: Arc::clone(&has_window),
            place,
            _lock: lock,
        };
        std::thread::Builder::new()
            .name("further starts".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let (token, sender) = (token.clone(), sender.clone());
                    let (has_window, wake) = (Arc::clone(&has_window), wake.clone());
                    // Each has its own thread, so that none keeps the others waiting.
                    let done = std::thread::Builder::new().spawn(move || {
                        if let Err(why) = answer(&stream, &token, &sender, &has_window, wake) {
                            log::warn!("a further start: {why}");
                        }
                    });
                    if let Err(why) = done {
                        log::warn!("a further start: {why}");
                    }
                }
            })?;
        Ok(Some(running))
    }

    /// The files of each start since the last time, which has none if no file was named.
    pub(crate) fn take(&self) -> Vec<Vec<String>> {
        self.has_window.store(true, Ordering::Relaxed);
        let starts = self.handed.try_iter().filter_map(|handed| {
            let files = take(&handed.files)?;
            let _ = handed.done.send(());
            Some(files)
        });
        starts.collect()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.place);
    }
}

/// A new file that no other user can read.
fn only_mine(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // On Windows the folder already is only the user's.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Passes the files of one further start on to the window.
fn answer(
    mut stream: &TcpStream,
    token: &str,
    sender: &Sender<Handed>,
    has_window: &AtomicBool,
    wake: impl Fn(),
) -> io::Result<()> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    writeln!(stream, "{GREETING}")?;
    let mut line = String::new();
    BufReader::new(stream.take(LIMIT)).read_line(&mut line)?;
    let sent: Value = serde_json::from_str(&line)?;
    let files = sent["files"].as_array().filter(|_| sent["token"] == token);
    let files = files.ok_or_else(|| io::Error::other("it is not one of this program"))?;
    let files = files.iter().filter_map(Value::as_str);

    let files = Arc::new(Mutex::new(Some(files.map(str::to_owned).collect())));
    let (done, is_done) = mpsc::channel();
    let handed = Handed {
        files: Arc::clone(&files),
        done,
    };
    // It ends the wait at once if the program is about to end.
    let _ = sender.send(handed);
    wake();
    let has_window = has_window.load(Ordering::Relaxed);
    let _ = is_done.recv_timeout(if has_window { BUSY } else { STARTING });
    let is_taken = take(&files).is_none();
    writeln!(stream, "{}", if is_taken { TAKEN } else { "" })
}

/// Hands the files to the program that runs with this settings folder. `false` if it has not taken
/// them: then they are for this one.
pub(crate) fn hand_over(dir: &Path, files: &[String]) -> bool {
    // The other one may be in another folder.
    let files = files.iter().map(|file| {
        let whole = std::path::absolute(file);
        whole.map_or_else(|_| file.clone(), |file| file.to_string_lossy().into_owned())
    });
    let files: Vec<_> = files.collect();
    let until = Instant::now() + PATIENCE;
    let found = loop {
        match find(dir) {
            // It may have started just now, and is not yet to be found.
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            found => break found,
        }
    };
    let done = found.and_then(|(stream, token)| send(stream, &token, &files));
    done.unwrap_or_else(|why| {
        log::warn!("the program that runs does not answer: {why}");
        false
    })
}

/// The program that runs, once it has said that it is one, and what it knows this one by.
fn find(dir: &Path) -> io::Result<(BufReader<TcpStream>, String)> {
    let told: Value = serde_json::from_slice(&std::fs::read(dir.join(PLACE))?)?;
    let port = told["port"].as_u64().and_then(|port| port.try_into().ok());
    let (Some(port), Some(token)) = (port, told["token"].as_str()) else {
        return Err(io::Error::other("it is not said where it is"));
    };
    let at = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let stream = TcpStream::connect_timeout(&at, PATIENCE)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let mut stream = BufReader::new(stream);
    if line(&mut stream)? != GREETING {
        return Err(io::Error::other("another program is there"));
    }
    Ok((stream, token.to_owned()))
}

fn send(mut stream: BufReader<TcpStream>, token: &str, files: &[String]) -> io::Result<bool> {
    let sent = json!({"token": token, "files": files});
    let mut to = stream.get_ref();
    to.write_all(format!("{sent}\n").as_bytes())?;
    // It says itself when it has waited long enough.
    to.set_read_timeout(Some(STARTING + PATIENCE + PATIENCE))?;
    Ok(line(&mut stream)? == TAKEN)
}

/// The next line, which is short.
fn line(stream: &mut BufReader<TcpStream>) -> io::Result<String> {
    let mut line = String::new();
    stream.take(64).read_line(&mut line)?;
    Ok(line.trim_end().to_owned())
}
