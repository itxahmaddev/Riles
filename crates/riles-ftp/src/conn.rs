//! The control and data connections.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use rustls_platform_verifier::Verifier;

use crate::{CancelToken, ConnectOptions, Credentials, Error, FtpUrl, Result, Security};

/// How often a waiting read looks at the cancel flag.
const POLL: Duration = Duration::from_millis(100);
const LINE_LIMIT: usize = 16 * 1024;
const REPLY_LIMIT: usize = 512 * 1024;

/// The token of the operation currently running, shared by every socket of a client.
pub(crate) type Cancel = Arc<Mutex<CancelToken>>;

#[derive(Debug, thiserror::Error)]
#[error("cancelled")]
struct Interrupted;

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        if let Some(inner) = error.get_ref() {
            if inner.is::<Interrupted>() {
                return Self::Cancelled;
            }
            if let Some(tls) = inner.downcast_ref::<rustls::Error>() {
                return Self::Tls(tls.to_string());
            }
        }
        Self::Io(error)
    }
}

pub(crate) struct Socket {
    tcp: TcpStream,
    cancel: Cancel,
    timeout: Duration,
}

impl Socket {
    fn connect(address: SocketAddr, cancel: &Cancel, timeout: Duration) -> Result<Self> {
        let tcp = TcpStream::connect_timeout(&address, timeout)?;
        tcp.set_read_timeout(Some(POLL.min(timeout)))?;
        tcp.set_write_timeout(Some(timeout))?;
        Ok(Self {
            tcp,
            cancel: cancel.clone(),
            timeout,
        })
    }
}

impl Read for Socket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let started = Instant::now();
        loop {
            let cancelled = self
                .cancel
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_cancelled();
            if cancelled {
                return Err(io::Error::other(Interrupted));
            }
            match self.tcp.read(buffer) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    if started.elapsed() >= self.timeout {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                }
                other => return other,
            }
        }
    }
}

impl Write for Socket {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.tcp.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

pub(crate) enum Stream {
    Plain(Socket),
    Tls(Box<StreamOwned<ClientConnection, Socket>>),
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buffer),
            Self::Tls(s) => s.read(buffer),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buffer),
            Self::Tls(s) => s.write(buffer),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

impl Stream {
    /// Ends the sending side, telling the server the data is complete.
    pub fn finish(mut self) -> Result<()> {
        if let Self::Tls(tls) = &mut self {
            tls.conn.send_close_notify();
        }
        self.flush()?;
        let socket = match &mut self {
            Self::Plain(s) => s,
            Self::Tls(s) => &mut s.sock,
        };
        socket.tcp.shutdown(std::net::Shutdown::Write)?;
        // Closing with unread bytes (TLS session tickets) would reset the connection and
        // could cost the server the end of the file, so read until it closes its side.
        let mut rest = [0; 4096];
        while socket.read(&mut rest).is_ok_and(|count| count > 0) {}
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Tls {
    config: Arc<ClientConfig>,
    server: ServerName<'static>,
}

impl Tls {
    fn new(host: &str, options: &ConnectOptions) -> Result<Self> {
        let failed = |e: rustls::Error| Error::Tls(e.to_string());
        // Deprecated only for lacking post-quantum key exchange; `ring` needs no extra build tools.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let roots = options
            .extra_roots
            .iter()
            .map(|der| CertificateDer::from(der.clone()));
        let verifier = if options.extra_roots.is_empty() {
            Verifier::new(provider.clone())
        } else {
            Verifier::new_with_extra_roots(roots, provider.clone())
        }
        .map_err(failed)?;
        // "dangerous" only names the way to plug in a verifier; this one is the system's.
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(failed)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth();
        let server = ServerName::try_from(host.to_owned())
            .map_err(|_| Error::InvalidAddress("the host is not valid"))?;
        Ok(Self {
            config: Arc::new(config),
            server,
        })
    }

    /// One configuration per client, so data connections resume the control session,
    /// which many servers require.
    fn wrap(&self, mut socket: Socket) -> Result<Stream> {
        let mut connection = ClientConnection::new(self.config.clone(), self.server.clone())
            .map_err(|e| Error::Tls(e.to_string()))?;
        while connection.is_handshaking() {
            connection.complete_io(&mut socket)?;
        }
        Ok(Stream::Tls(Box::new(StreamOwned::new(connection, socket))))
    }
}

pub(crate) struct Reply {
    pub code: u16,
    pub text: String,
}

impl Reply {
    pub fn error(self) -> Error {
        Error::Server {
            code: self.code,
            message: self.text,
        }
    }

    pub fn expect(self, class: u16) -> Result<Self> {
        if self.code / 100 == class {
            Ok(self)
        } else {
            Err(self.error())
        }
    }
}

pub(crate) struct Control {
    /// `None` only while the connection is being upgraded to TLS.
    stream: Option<Stream>,
    pending: Vec<u8>,
    peer: SocketAddr,
    tls: Option<Tls>,
    cancel: Cancel,
    timeout: Duration,
    /// The server lists `MLST` among its features.
    pub mlsd: bool,
}

impl Control {
    /// Connects, secures the connection and logs in.
    pub fn open(
        url: &FtpUrl,
        credentials: &Credentials,
        options: &ConnectOptions,
        cancel: &Cancel,
    ) -> Result<Self> {
        let tls = match url.security {
            Security::Plain => None,
            _ => Some(Tls::new(&url.host, options)?),
        };
        let mut failure = io::Error::from(io::ErrorKind::AddrNotAvailable);
        let mut socket = None;
        for address in (url.host.as_str(), url.port).to_socket_addrs()? {
            match Socket::connect(address, cancel, options.timeout) {
                Ok(connected) => {
                    socket = Some((connected, address));
                    break;
                }
                Err(Error::Io(e)) => failure = e,
                Err(e) => return Err(e),
            }
        }
        let Some((socket, peer)) = socket else {
            return Err(failure.into());
        };
        let stream = match (&tls, url.security) {
            (Some(tls), Security::Implicit) => tls.wrap(socket)?,
            _ => Stream::Plain(socket),
        };
        let mut control = Self {
            stream: Some(stream),
            pending: Vec::new(),
            peer,
            tls,
            cancel: cancel.clone(),
            timeout: options.timeout,
            mlsd: false,
        };
        control.reply()?.expect(2)?;
        if url.security == Security::Explicit {
            control.upgrade()?;
        }
        control.login(credentials)?;
        if control.tls.is_some() {
            control.command("PBSZ 0")?.expect(2)?;
            control.command("PROT P")?.expect(2)?;
        }
        let features = control.command("FEAT")?;
        if features.code / 100 == 2 {
            let features = features.text.to_ascii_uppercase();
            control.mlsd = features.lines().any(|l| l.trim().starts_with("MLST"));
            if features.lines().any(|l| l.trim() == "UTF8") {
                control.command("OPTS UTF8 ON")?;
            }
        }
        control.command("TYPE I")?.expect(2)?;
        Ok(control)
    }

    fn upgrade(&mut self) -> Result<()> {
        self.command("AUTH TLS")?.expect(2)?;
        // Anything already received was sent unprotected and must not pass as protected.
        if !self.pending.is_empty() {
            return Err(Error::Protocol("data ahead of the TLS handshake"));
        }
        let (Some(tls), Some(Stream::Plain(socket))) = (&self.tls, self.stream.take()) else {
            return Err(Error::Protocol("cannot start TLS"));
        };
        self.stream = Some(tls.wrap(socket)?);
        Ok(())
    }

    fn login(&mut self, credentials: &Credentials) -> Result<()> {
        let (user, password) = (credentials.user(), credentials.password());
        if [user, password]
            .iter()
            .any(|s| s.contains(['\r', '\n', '\0']))
        {
            return Err(Error::LoginFailed);
        }
        let mut reply = self.command(&format!("USER {user}"))?;
        if reply.code == 331 {
            reply = self.command(&format!("PASS {password}"))?;
        }
        match reply.code {
            200..=299 => Ok(()),
            // The reply text is dropped: a server may echo what it was sent.
            _ => Err(Error::LoginFailed),
        }
    }

    fn stream(&mut self) -> Result<&mut Stream> {
        self.stream.as_mut().ok_or(Error::Protocol("not connected"))
    }

    pub fn command(&mut self, line: &str) -> Result<Reply> {
        self.send(line)?;
        self.reply()
    }

    fn send(&mut self, line: &str) -> Result<()> {
        if line.contains(['\r', '\n', '\0']) {
            return Err(Error::Protocol("a command cannot span lines"));
        }
        let stream = self.stream()?;
        stream.write_all(format!("{line}\r\n").as_bytes())?;
        stream.flush()?;
        Ok(())
    }

    fn line(&mut self) -> Result<String> {
        loop {
            if let Some(end) = self.pending.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.pending.drain(..=end).collect();
                return Ok(String::from_utf8_lossy(&line)
                    .trim_end_matches(['\r', '\n'])
                    .to_owned());
            }
            if self.pending.len() > LINE_LIMIT {
                return Err(Error::Protocol("a line is too long"));
            }
            let mut buffer = [0; 4096];
            let count = self.stream()?.read(&mut buffer)?;
            if count == 0 {
                return Err(io::Error::from(io::ErrorKind::ConnectionAborted).into());
            }
            self.pending.extend_from_slice(&buffer[..count]);
        }
    }

    pub fn reply(&mut self) -> Result<Reply> {
        let first = self.line()?;
        let code = first
            .get(..3)
            .and_then(|c| c.parse::<u16>().ok())
            .filter(|c| (100..600).contains(c))
            .ok_or(Error::Protocol("no reply code"))?;
        let mut text = first.get(4..).unwrap_or_default().to_owned();
        if first.as_bytes().get(3) == Some(&b'-') {
            let last = format!("{code} ");
            loop {
                let line = self.line()?;
                text.push('\n');
                if let Some(rest) = line.strip_prefix(&last) {
                    text.push_str(rest);
                    break;
                }
                text.push_str(&line);
                if text.len() > REPLY_LIMIT {
                    return Err(Error::Protocol("a reply is too long"));
                }
            }
        }
        Ok(Reply { code, text })
    }

    /// Passive mode. Only the port is taken from the reply: the data connection goes to the
    /// server already connected to, whatever address the reply names.
    fn passive_port(&mut self) -> Result<u16> {
        let extended = self.command("EPSV")?;
        let port = if extended.code == 229 {
            extended
                .text
                .split_once("(|||")
                .and_then(|(_, rest)| rest.split('|').next())
                .and_then(|port| port.parse().ok())
        } else if self.peer.is_ipv4() {
            let reply = self.command("PASV")?.expect(2)?;
            let numbers: Vec<u8> = reply
                .text
                .split(|c: char| !c.is_ascii_digit())
                .filter(|s| !s.is_empty())
                .filter_map(|s| s.parse().ok())
                .collect();
            numbers
                .last_chunk::<2>()
                .filter(|_| numbers.len() >= 6)
                .map(|&[high, low]| u16::from_be_bytes([high, low]))
        } else {
            return Err(extended.error());
        };
        port.filter(|&p| p != 0)
            .ok_or(Error::Protocol("no passive port"))
    }

    /// Starts a command that moves data and returns the data connection.
    /// The caller ends it and then calls [`Control::completed`].
    pub fn data(&mut self, command: &str) -> Result<Stream> {
        let mut address = self.peer;
        address.set_port(self.passive_port()?);
        let socket = Socket::connect(address, &self.cancel, self.timeout)?;
        let reply = self.command(command)?;
        if reply.code / 100 != 1 {
            return Err(reply.error());
        }
        match &self.tls {
            Some(tls) => tls.wrap(socket),
            None => Ok(Stream::Plain(socket)),
        }
    }

    pub fn completed(&mut self) -> Result<()> {
        self.reply()?.expect(2).map(drop)
    }
}
