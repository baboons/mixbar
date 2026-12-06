//! Unix-domain socket server: newline-delimited JSON requests and responses.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use anyhow::{Context, Result, bail};

use crate::engine::Engine;

pub struct Server {
    path: PathBuf,
}

impl Server {
    /// Binds the socket and serves requests on background threads until the process exits.
    pub fn start(engine: Arc<Engine>, path: &Path) -> Result<Server> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        if path.exists() {
            if UnixStream::connect(path).is_ok() {
                bail!("another Mixbar engine is already running (socket {})", path.display());
            }
            fs::remove_file(path).with_context(|| format!("removing stale socket {}", path.display()))?;
        }
        let listener = UnixListener::bind(path).with_context(|| format!("binding {}", path.display()))?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        log::info!("listening on {}", path.display());

        thread::Builder::new().name("mixbar-server".into()).spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => {
                        let engine = engine.clone();
                        let _ = thread::Builder::new().name("mixbar-client".into()).spawn(move || serve(engine, stream));
                    }
                    Err(err) => log::warn!("accept failed: {err}"),
                }
            }
        })?;
        Ok(Server { path: path.to_owned() })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn serve(engine: Arc<Engine>, stream: UnixStream) {
    let Ok(read_half) = stream.try_clone() else { return };
    let mut writer = stream;
    for line in BufReader::new(read_half).lines() {
        let Ok(line) = line else { return };
        if line.trim().is_empty() {
            continue;
        }
        let response = engine.handle_json(&line);
        if writer.write_all(response.as_bytes()).and_then(|_| writer.write_all(b"\n")).and_then(|_| writer.flush()).is_err() {
            return;
        }
    }
}
