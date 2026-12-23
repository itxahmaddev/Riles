//! A small FTP server inside the test process, serving an in-memory tree.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};

pub const PASSWORD: &str = "s3cret-pass";

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Mode {
    #[default]
    Plain,
    Implicit,
    Explicit,
}

#[derive(Default)]
pub struct State {
    /// Path to content; `None` is a folder.
    pub tree: BTreeMap<String, Option<Vec<u8>>>,
    pub commands: Vec<String>,
    /// Added verbatim to every listing of the folder.
    pub extra: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Default)]
pub struct Options {
    pub mode: Mode,
    pub without_mlsd: bool,
    /// Sends and accepts file data in small slow pieces.
    pub slow: bool,
}

pub struct Server {
    pub port: u16,
    pub state: Arc<Mutex<State>>,
    pub certificate: Vec<u8>,
}

impl Server {
    pub fn start(options: Options) -> Self {
        let key = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()]).unwrap();
        let certificate = key.cert.der().to_vec();
        let private =
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.signing_key.serialize_der()));
        // Deprecated only for lacking post-quantum key exchange; `ring` needs no extra build tools.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = Arc::new(
            ServerConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![key.cert.der().clone()], private)
                .unwrap(),
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (state, config, options) = (shared.clone(), config.clone(), options.clone());
                thread::spawn(move || {
                    let _ = session(stream, &state, &config, &options);
                });
            }
        });
        Self {
            port,
            state,
            certificate,
        }
    }

    pub fn put(&self, path: &str, content: &[u8]) {
        self.state
            .lock()
            .unwrap()
            .tree
            .insert(path.into(), Some(content.into()));
    }

    pub fn folder(&self, path: &str) {
        self.state.lock().unwrap().tree.insert(path.into(), None);
    }

    pub fn file(&self, path: &str) -> Option<Vec<u8>> {
        self.state.lock().unwrap().tree.get(path).cloned().flatten()
    }

    pub fn has(&self, path: &str) -> bool {
        self.state.lock().unwrap().tree.contains_key(path)
    }

    pub fn commands(&self) -> Vec<String> {
        self.state.lock().unwrap().commands.clone()
    }
}

trait Duplex: Read + Write {
    fn finish(&mut self) {}
}
impl Duplex for TcpStream {}
impl Duplex for StreamOwned<ServerConnection, TcpStream> {
    fn finish(&mut self) {
        self.conn.send_close_notify();
        let _ = self.flush();
    }
}

fn secure(stream: TcpStream, config: &Arc<ServerConfig>) -> std::io::Result<Box<dyn Duplex>> {
    let connection = ServerConnection::new(config.clone()).map_err(std::io::Error::other)?;
    Ok(Box::new(StreamOwned::new(connection, stream)))
}

fn parent(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some(("", _)) | None => "/",
        Some((parent, _)) => parent,
    }
}

fn listing(state: &State, folder: &str, mlsd: bool) -> String {
    let mut text = String::new();
    for (path, content) in &state.tree {
        if parent(path) != folder {
            continue;
        }
        let name = path.rsplit('/').next().unwrap();
        let size = content.as_ref().map_or(0, Vec::len);
        let folder = content.is_none();
        if mlsd {
            let kind = if folder { "dir" } else { "file" };
            text += &format!("type={kind};size={size};modify=20240101000000; {name}\r\n");
        } else {
            let kind = if folder { 'd' } else { '-' };
            text += &format!("{kind}rw-r--r-- 1 u g {size} Jan 1 2024 {name}\r\n");
        }
    }
    for line in state.extra.get(folder).into_iter().flatten() {
        text += line;
        text += "\r\n";
    }
    text
}

fn session(
    stream: TcpStream,
    state: &Mutex<State>,
    config: &Arc<ServerConfig>,
    options: &Options,
) -> std::io::Result<()> {
    let raw = stream.try_clone()?;
    let mut control: BufReader<Box<dyn Duplex>> =
        BufReader::new(if options.mode == Mode::Implicit {
            secure(stream, config)?
        } else {
            Box::new(stream)
        });
    let mut passive = None;
    let mut protected = false;
    let mut logged_in = false;
    let mut user = String::new();
    let mut folder = "/".to_owned();
    let mut renaming = String::new();
    let say = |control: &mut BufReader<Box<dyn Duplex>>, text: &str| {
        let stream = control.get_mut();
        stream.write_all(format!("{text}\r\n").as_bytes())?;
        stream.flush()
    };
    say(&mut control, "220-Test server\r\n220 ready")?;
    loop {
        let mut line = String::new();
        if control.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let line = line.trim_end_matches(['\r', '\n']);
        state.lock().unwrap().commands.push(line.to_owned());
        let (command, argument) = line.split_once(' ').unwrap_or((line, ""));
        let argument = argument.to_owned();
        let reply = match command {
            "AUTH" if options.mode == Mode::Explicit => {
                say(&mut control, "234 go")?;
                control = BufReader::new(secure(raw.try_clone()?, config)?);
                continue;
            }
            "USER" => {
                user = argument;
                "331 password".into()
            }
            "PASS" => {
                logged_in = user == "anonymous" || (user == "me" && argument == PASSWORD);
                if logged_in {
                    "230 in".into()
                } else {
                    format!("530 wrong: {argument}")
                }
            }
            "QUIT" => return say(&mut control, "221 bye"),
            _ if !logged_in => "530 log in first".into(),
            "FEAT" if options.without_mlsd => "211-Features\r\n UTF8\r\n211 end".into(),
            "FEAT" => "211-Features\r\n MLST type*;size*;\r\n UTF8\r\n211 end".into(),
            "NOOP" | "OPTS" | "TYPE" | "PBSZ" => "200 ok".into(),
            "PROT" => {
                protected = true;
                "200 ok".into()
            }
            "CWD" => {
                let found =
                    argument == "/" || state.lock().unwrap().tree.get(&argument) == Some(&None);
                if found {
                    folder = argument;
                    "250 ok".into()
                } else {
                    "550 no such folder".into()
                }
            }
            "PASV" => {
                let listener = TcpListener::bind("127.0.0.1:0")?;
                let [high, low] = listener.local_addr()?.port().to_be_bytes();
                passive = Some(listener);
                // A wrong address on purpose: the client must ignore it.
                format!("227 passive (10,255,255,1,{high},{low})")
            }
            "EPSV" if options.without_mlsd => "500 unknown".into(),
            "EPSV" => {
                let listener = TcpListener::bind("127.0.0.1:0")?;
                let port = listener.local_addr()?.port();
                passive = Some(listener);
                format!("229 passive (|||{port}|)")
            }
            "MLSD" | "LIST" | "RETR" | "STOR" => {
                let Some(listener) = passive.take() else {
                    say(&mut control, "425 no passive")?;
                    continue;
                };
                let (stream, _) = listener.accept()?;
                let outgoing = {
                    let state = state.lock().unwrap();
                    let is_folder = |p: &str| p == "/" || state.tree.get(p) == Some(&None);
                    match command {
                        "MLSD" => is_folder(&argument)
                            .then(|| listing(&state, &argument, true).into_bytes()),
                        "LIST" => Some(listing(&state, &folder, false).into_bytes()),
                        "RETR" => state.tree.get(&argument).cloned().flatten(),
                        _ => Some(Vec::new()),
                    }
                };
                let Some(outgoing) = outgoing else {
                    say(&mut control, "550 not there")?;
                    continue;
                };
                say(&mut control, "150 opening")?;
                let mut data: Box<dyn Duplex> = if protected {
                    secure(stream, config)?
                } else {
                    Box::new(stream)
                };
                // Completes the handshake even when there will be no data.
                data.flush()?;
                if command == "STOR" {
                    let mut chunk = [0; 4096];
                    state
                        .lock()
                        .unwrap()
                        .tree
                        .insert(argument.clone(), Some(Vec::new()));
                    loop {
                        let count = data.read(&mut chunk)?;
                        if count == 0 {
                            break;
                        }
                        if let Some(Some(file)) = state.lock().unwrap().tree.get_mut(&argument) {
                            file.extend_from_slice(&chunk[..count]);
                        }
                        if options.slow {
                            thread::sleep(Duration::from_millis(20));
                        }
                    }
                } else if options.slow && command == "RETR" {
                    for chunk in outgoing.chunks(1024) {
                        data.write_all(chunk)?;
                        data.flush()?;
                        thread::sleep(Duration::from_millis(50));
                    }
                } else {
                    data.write_all(&outgoing)?;
                }
                data.finish();
                drop(data);
                "226 done".into()
            }
            "SIZE" => match state.lock().unwrap().tree.get(&argument) {
                Some(Some(content)) => format!("213 {}", content.len()),
                _ => "550 not a file".into(),
            },
            "MKD" => {
                state.lock().unwrap().tree.insert(argument, None);
                "257 made".into()
            }
            "DELE" => match state.lock().unwrap().tree.remove(&argument) {
                Some(_) => "250 gone".into(),
                None => "550 not there".into(),
            },
            "RMD" => {
                let mut state = state.lock().unwrap();
                if state.tree.keys().any(|p| parent(p) == argument) {
                    "550 not empty".into()
                } else {
                    state.tree.remove(&argument);
                    "250 gone".into()
                }
            }
            "RNFR" => {
                renaming = argument;
                "350 to what".into()
            }
            "RNTO" => {
                let mut state = state.lock().unwrap();
                let inside = format!("{renaming}/");
                let moved: Vec<String> = state
                    .tree
                    .keys()
                    .filter(|p| **p == renaming || p.starts_with(&inside))
                    .cloned()
                    .collect();
                for path in moved {
                    let content = state.tree.remove(&path).unwrap();
                    let target = format!("{argument}{}", &path[renaming.len()..]);
                    // Replaces silently, as many servers do.
                    state.tree.insert(target, content);
                }
                "250 renamed".into()
            }
            _ => "502 unknown".into(),
        };
        say(&mut control, &reply)?;
    }
}
