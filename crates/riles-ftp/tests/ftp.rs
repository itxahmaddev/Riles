mod server;

use std::fs;
use std::time::Duration;

use riles_ftp::*;
use server::{Mode, Options, PASSWORD, Server};
use tempfile::tempdir;

fn url(server: &Server, scheme: &str) -> FtpUrl {
    FtpUrl::parse(&format!("{scheme}://127.0.0.1:{}/", server.port))
        .unwrap()
        .0
}

fn options(server: &Server) -> ConnectOptions {
    ConnectOptions {
        timeout: Duration::from_secs(10),
        extra_roots: vec![server.certificate.clone()],
    }
}

fn connect(server: &Server, scheme: &str) -> FtpClient {
    FtpClient::connect(
        &url(server, scheme),
        &Credentials::new("me", PASSWORD),
        &options(server),
        &CancelToken::new(),
    )
    .unwrap()
}

fn start(mode: Mode, without_mlsd: bool) -> Server {
    Server::start(Options {
        mode,
        without_mlsd,
        slow: false,
    })
}

fn download(
    client: &mut FtpClient,
    path: &str,
    into: &std::path::Path,
    conflict: Conflict,
) -> Result<TransferReport> {
    client.download(path, into, conflict, &CancelToken::new(), &mut |_| {})
}

#[test]
fn transfers_work_plain_and_over_tls() {
    for (mode, scheme, without_mlsd) in [
        (Mode::Plain, "ftp", false),
        (Mode::Plain, "ftp", true),
        (Mode::Explicit, "ftpes", false),
        (Mode::Implicit, "ftps", false),
    ] {
        let server = start(mode, without_mlsd);
        let cancel = CancelToken::new();
        let temp = tempdir().unwrap();
        let source = temp.path().join("data");
        fs::create_dir_all(source.join("sub")).unwrap();
        fs::write(source.join("a b.txt"), "alpha".repeat(100_000)).unwrap();
        fs::write(source.join("sub/empty"), "").unwrap();

        let mut client = connect(&server, scheme);
        let mut last = Progress::default();
        let report = client
            .upload(&source, "/", Conflict::Fail, &cancel, &mut |p| {
                last = p.clone();
            })
            .unwrap();
        assert_eq!(report.files.len(), 2, "{scheme}");
        assert_eq!(last.processed_bytes, 500_000);
        assert_eq!(last.processed_items, last.total_items);
        assert_eq!(server.file("/data/a b.txt").unwrap().len(), 500_000);
        assert_eq!(server.file("/data/sub/empty").unwrap(), b"");

        let names: Vec<_> = client
            .list("/data", &cancel)
            .unwrap()
            .into_iter()
            .map(|e| (e.name, e.kind))
            .collect();
        assert_eq!(
            names,
            [
                ("a b.txt".to_owned(), EntryKind::File),
                ("sub".to_owned(), EntryKind::Folder)
            ]
        );

        let out = temp.path().join("out");
        download(&mut client, "/data", &out, Conflict::Fail).unwrap();
        assert_eq!(fs::read(out.join("data/a b.txt")).unwrap().len(), 500_000);
        assert_eq!(fs::read(out.join("data/sub/empty")).unwrap(), b"");

        client.create_folder("/new", &cancel).unwrap();
        client.rename("/data", "moved", &cancel).unwrap();
        assert!(server.has("/moved/sub/empty") && !server.has("/data"));
        client.delete("/moved", &cancel).unwrap();
        client.delete("/new", &cancel).unwrap();
        assert!(server.state.lock().unwrap().tree.is_empty());
        client.close();
    }
}

#[test]
fn nothing_existing_is_replaced() {
    let server = start(Mode::Plain, false);
    server.put("/a.txt", b"remote");
    server.put("/b.txt", b"other");
    let cancel = CancelToken::new();
    let mut client = connect(&server, "ftp");
    let temp = tempdir().unwrap();
    let local = temp.path().join("a.txt");
    fs::write(&local, "local").unwrap();

    assert!(matches!(
        client.rename("/a.txt", "b.txt", &cancel),
        Err(Error::Exists(_))
    ));
    assert!(matches!(
        client.create_folder("/A.TXT", &cancel),
        Err(Error::Exists(_))
    ));
    assert!(matches!(
        client.upload(&local, "/", Conflict::Fail, &cancel, &mut |_| {}),
        Err(Error::Exists(_))
    ));
    let skipped = client
        .upload(&local, "/", Conflict::Skip, &cancel, &mut |_| {})
        .unwrap();
    assert_eq!((skipped.files.len(), skipped.skipped.len()), (0, 1));
    client
        .upload(&local, "/", Conflict::Rename, &cancel, &mut |_| {})
        .unwrap();
    assert_eq!(server.file("/a.txt").unwrap(), b"remote");
    assert_eq!(server.file("/a (2).txt").unwrap(), b"local");

    assert!(matches!(
        download(&mut client, "/a.txt", temp.path(), Conflict::Fail),
        Err(Error::Exists(_))
    ));
    download(&mut client, "/a.txt", temp.path(), Conflict::Rename).unwrap();
    assert_eq!(fs::read_to_string(&local).unwrap(), "local");
    assert_eq!(
        fs::read_to_string(temp.path().join("a (2).txt")).unwrap(),
        "remote"
    );
}

#[test]
fn names_from_the_server_cannot_escape() {
    for name in ["../evil", "..\\evil", "C:evil", ".. ", "/evil"] {
        let server = start(Mode::Plain, false);
        server.folder("/d");
        server.put("/d/good", b"x");
        server
            .state
            .lock()
            .unwrap()
            .extra
            .insert("/d".into(), vec![format!("type=file;size=1; {name}")]);
        let mut client = connect(&server, "ftp");
        let temp = tempdir().unwrap();
        let out = temp.path().join("out");
        assert!(
            matches!(
                download(&mut client, "/d", &out, Conflict::Rename),
                Err(Error::UnsafeName(_))
            ),
            "{name}"
        );
        assert!(!out.exists() && !temp.path().join("evil").exists());
        if name.contains(['/', '\\']) {
            assert_eq!(client.list("/d", &CancelToken::new()).unwrap().len(), 1);
        }
    }
}

#[test]
fn bad_login_and_commands_hidden_in_paths() {
    let server = start(Mode::Plain, false);
    let error = FtpClient::connect(
        &url(&server, "ftp"),
        &Credentials::new("me", "wrong-secret"),
        &ConnectOptions::default(),
        &CancelToken::new(),
    )
    .err()
    .unwrap();
    assert!(matches!(error, Error::LoginFailed));
    assert!(!format!("{error:?} {error}").contains("wrong-secret"));

    FtpClient::connect(
        &url(&server, "ftp"),
        &Credentials::anonymous(),
        &ConnectOptions::default(),
        &CancelToken::new(),
    )
    .unwrap();

    let mut client = connect(&server, "ftp");
    let cancel = CancelToken::new();
    assert!(client.delete("/x\r\nDELE /y", &cancel).is_err());
    assert!(client.delete("/", &cancel).is_err());
    assert!(client.create_folder("/a/../b", &cancel).is_err());
    assert!(!server.commands().iter().any(|c| c.starts_with("DELE")));
}

#[test]
fn untrusted_certificates_are_refused_before_the_password_is_sent() {
    for (mode, scheme) in [(Mode::Implicit, "ftps"), (Mode::Explicit, "ftpes")] {
        let server = start(mode, false);
        let result = FtpClient::connect(
            &url(&server, scheme),
            &Credentials::new("me", PASSWORD),
            &ConnectOptions::default(),
            &CancelToken::new(),
        );
        assert!(matches!(result, Err(Error::Tls(_))), "{:?}", result.err());
        assert!(!server.commands().iter().any(|c| c.starts_with("PASS")));
    }
    // A server without TLS is not used in the clear.
    let server = start(Mode::Plain, false);
    let result = FtpClient::connect(
        &url(&server, "ftpes"),
        &Credentials::new("me", PASSWORD),
        &ConnectOptions::default(),
        &CancelToken::new(),
    );
    assert!(result.is_err());
    assert!(!server.commands().iter().any(|c| c.starts_with("USER")));
}

#[test]
fn cancelling_removes_the_partial_file_and_the_client_stays_usable() {
    let server = Server::start(Options {
        slow: true,
        ..Default::default()
    });
    server.put("/big", &vec![7; 200_000]);
    let mut client = connect(&server, "ftp");
    let temp = tempdir().unwrap();

    let cancel = CancelToken::new();
    let result = client.download("/big", temp.path(), Conflict::Fail, &cancel, &mut |p| {
        if p.processed_bytes > 0 {
            cancel.cancel();
        }
    });
    assert!(matches!(result, Err(Error::Cancelled)));
    assert!(!temp.path().join("big").exists());

    let local = temp.path().join("up");
    fs::write(&local, vec![1; 8 * 1024 * 1024]).unwrap();
    let cancel = CancelToken::new();
    let result = client.upload(&local, "/", Conflict::Fail, &cancel, &mut |p| {
        if p.processed_bytes > 0 {
            cancel.cancel();
        }
    });
    assert!(matches!(result, Err(Error::Cancelled)));
    assert!(!server.has("/up"));
    assert_eq!(client.list("/", &CancelToken::new()).unwrap().len(), 1);
}
