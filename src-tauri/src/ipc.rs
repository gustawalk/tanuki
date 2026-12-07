use fs2::FileExt;
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
        net::UnixDatagram,
    },
    path::{Path, PathBuf},
    time::Duration,
};
use tanuki_event::{MAX_PACKET, Message, Packet};

fn endpoint() -> io::Result<PathBuf> {
    let uid = unsafe { libc::geteuid() };
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{uid}")));
    Ok(runtime.join("tanuki").join("control.sock"))
}

pub fn send(message: Message) -> io::Result<()> {
    let socket = UnixDatagram::unbound()?;
    socket.set_nonblocking(true)?;
    let packet = serde_json::to_vec(&Packet::new(message))?;
    if packet.len() > MAX_PACKET {
        return Err(io::Error::other(
            "Tanuki event exceeds its packet size limit",
        ));
    }
    let path = endpoint()?;
    for attempt in 0..5 {
        match socket.send_to(&packet, &path) {
            Ok(_) => return Ok(()),
            Err(err) if err.kind() == io::ErrorKind::WouldBlock && attempt < 4 => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(err) => return Err(err),
        }
    }
    unreachable!()
}

pub struct Server {
    socket: UnixDatagram,
    path: PathBuf,
    _lock: File,
}

impl Server {
    pub fn bind() -> io::Result<Option<Self>> {
        let path = endpoint()?;
        let parent = path.parent().unwrap();
        ensure_private(parent)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(parent.join("instance.lock"))?;
        match FileExt::try_lock_exclusive(&lock) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(None),
            Err(error) => return Err(error),
        }
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let socket = UnixDatagram::bind(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        socket.set_nonblocking(true)?;
        Ok(Some(Self {
            socket,
            path,
            _lock: lock,
        }))
    }

    pub fn messages(&self) -> impl Iterator<Item = Message> + '_ {
        let mut buffer = [0; MAX_PACKET + 1];
        (0..64)
            .map_while(move |_| {
                self.socket
                    .recv(&mut buffer)
                    .ok()
                    .map(|size| Packet::parse(&buffer[..size]).map(|packet| packet.message))
            })
            .flatten()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn ensure_private(path: &Path) -> io::Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Tanuki needs a user-private runtime directory",
        ));
    }
    Ok(())
}
