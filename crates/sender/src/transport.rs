//! 窓と送出役をつなぐ、同じ PC の中だけの通信（#43）。
//!
//! - Windows：名前付きパイプ（[`crate::win`]）。ほかの PC からの接続は断り、権限はいまの利用者だけ
//! - macOS：Unix ドメインソケット。いまの利用者だけが使えるフォルダ（[`crate::paths::runtime_dir`]）に置く
//!
//! 1行に1つの JSON（[`livecarrier_core::ipc`]）。窓が頼みを書き、送出役が答えを書く。

use livecarrier_core::ipc::MAX_LINE;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;

/// つながった1本。読む側と書く側に分けて持つ。
pub struct Conn {
    reader: Box<dyn BufRead + Send>,
    writer: Box<dyn Write + Send>,
}

impl Conn {
    fn new<R: Read + Send + 'static, W: Write + Send + 'static>(r: R, w: W) -> Self {
        Self {
            reader: Box::new(BufReader::new(r)),
            writer: Box::new(w),
        }
    }

    /// 1行を読む。つながりが閉じたら `None`。[`MAX_LINE`] より長い行はエラーにする。
    pub fn read_line(&mut self) -> io::Result<Option<String>> {
        let mut buf = Vec::new();
        let n = (&mut self.reader)
            .take(MAX_LINE as u64 + 1)
            .read_until(b'\n', &mut buf)?;
        if n == 0 {
            return Ok(None);
        }
        if buf.len() > MAX_LINE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a line is longer than the limit",
            ));
        }
        if buf.last() != Some(&b'\n') {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the line was cut off",
            ));
        }
        String::from_utf8(buf)
            .map(Some)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "a line is not UTF-8"))
    }

    /// 1行を書く（`line` は `\n` で終わる）。
    pub fn write_line(&mut self, line: &str) -> io::Result<()> {
        self.writer.write_all(line.as_bytes())?;
        self.writer.flush()
    }
}

/// 送出役が窓を待つ口。
pub struct Listener {
    #[cfg(unix)]
    inner: std::os::unix::net::UnixListener,
    #[cfg(windows)]
    inner: crate::win::PipeListener,
}

/// 同じ利用者の送出役が、もう動いている。
#[derive(Debug)]
pub struct AlreadyRunning;

impl Listener {
    /// 口を開く。ほかの送出役がもう口を開いていれば [`AlreadyRunning`]。
    pub fn bind(runtime_dir: &Path) -> io::Result<Result<Self, AlreadyRunning>> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            use std::os::unix::net::{UnixListener, UnixStream};
            let path = crate::paths::socket_path(runtime_dir);
            if path.exists() {
                if UnixStream::connect(&path).is_ok() {
                    return Ok(Err(AlreadyRunning));
                }
                // 前の送出役が残したソケット
                std::fs::remove_file(&path)?;
            }
            let inner = UnixListener::bind(&path)?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            Ok(Ok(Self { inner }))
        }
        #[cfg(windows)]
        {
            let _ = runtime_dir;
            let name = crate::paths::pipe_name()?;
            match crate::win::PipeListener::bind(&name) {
                Ok(inner) => Ok(Ok(Self { inner })),
                // FILE_FLAG_FIRST_PIPE_INSTANCE で、同じ名前のパイプがあると断られる
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Ok(Err(AlreadyRunning)),
                Err(e) => Err(e),
            }
        }
    }

    /// 窓がつなぐのを待つ。
    pub fn accept(&mut self) -> io::Result<Conn> {
        #[cfg(unix)]
        {
            let (stream, _) = self.inner.accept()?;
            let writer = stream.try_clone()?;
            Ok(Conn::new(stream, writer))
        }
        #[cfg(windows)]
        {
            let file = self.inner.accept()?;
            let writer = file.try_clone()?;
            Ok(Conn::new(file, writer))
        }
    }
}

/// 窓の側から送出役につなぐ。`sender_exe` は窓が起動する送出役の実行ファイル（Windows ではつないだ先がこれか確かめる）。
pub fn connect(runtime_dir: &Path, sender_exe: &Path) -> io::Result<Conn> {
    #[cfg(unix)]
    {
        let _ = sender_exe;
        let stream =
            std::os::unix::net::UnixStream::connect(crate::paths::socket_path(runtime_dir))?;
        let writer = stream.try_clone()?;
        Ok(Conn::new(stream, writer))
    }
    #[cfg(windows)]
    {
        let _ = runtime_dir;
        let file = crate::win::connect_pipe(&crate::paths::pipe_name()?, sender_exe)?;
        let writer = file.try_clone()?;
        Ok(Conn::new(file, writer))
    }
}
