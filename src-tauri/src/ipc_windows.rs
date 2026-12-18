use std::{
    cell::Cell,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};

use tanuki_event::{MAX_PACKET, Message, Packet};
use windows_sys::Win32::{
    Foundation::{
        ERROR_ACCESS_DENIED, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
        ERROR_PIPE_LISTENING, HANDLE, INVALID_HANDLE_VALUE, LocalFree,
    },
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        },
        GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    Storage::FileSystem::{
        CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_READ_ATTRIBUTES, FILE_READ_DATA,
        FILE_WRITE_DATA, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION,
        SECURITY_SQOS_PRESENT, SYNCHRONIZE, WriteFile,
    },
    System::{
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
            PIPE_NOWAIT, PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE,
            PeekNamedPipe,
        },
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{
            GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn own_handle(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn user_sid(process: HANDLE) -> io::Result<String> {
    let mut token = null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = own_handle(token)?;
    let mut storage = [0usize; 128];
    let mut size = 0;
    unsafe {
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            storage.as_mut_ptr().cast(),
            size_of_val(&storage) as u32,
            &mut size,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let user = &*storage.as_ptr().cast::<TOKEN_USER>();
        let mut sid = null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut sid) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut len = 0;
        while *sid.add(len) != 0 {
            len += 1;
        }
        let value = String::from_utf16_lossy(std::slice::from_raw_parts(sid, len));
        LocalFree(sid.cast());
        Ok(value)
    }
}

fn endpoint() -> io::Result<(Vec<u16>, String)> {
    let sid = user_sid(unsafe { GetCurrentProcess() })?;
    let mut session = 0;
    if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((wide(&format!(r"\\.\pipe\tanuki-{sid}-{session}")), sid))
}

pub fn send(message: Message) -> io::Result<()> {
    let (name, sid) = endpoint()?;
    send_to(message, &name, &sid)
}

fn send_to(message: Message, name: &[u16], sid: &str) -> io::Result<()> {
    let packet = serde_json::to_vec(&Packet::new(message))?;
    if packet.len() > MAX_PACKET {
        return Err(io::Error::other(
            "Tanuki event exceeds its packet size limit",
        ));
    }
    for attempt in 0..10 {
        let pipe = own_handle(unsafe {
            CreateFileW(
                name.as_ptr(),
                FILE_WRITE_DATA | FILE_READ_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                0,
                null(),
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                null_mut(),
            )
        });
        let pipe = match pipe {
            Ok(pipe) => pipe,
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) && attempt < 9 => {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            Err(error) => return Err(error),
        };
        unsafe {
            let mut pid = 0;
            if GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) == 0 {
                return Err(io::Error::last_os_error());
            }
            let process = own_handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid))?;
            if user_sid(process.as_raw_handle())? != sid {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            let mut written = 0;
            if WriteFile(
                pipe.as_raw_handle(),
                packet.as_ptr(),
                packet.len() as u32,
                &mut written,
                null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            if written as usize != packet.len() {
                return Err(io::ErrorKind::WriteZero.into());
            }
        }
        let deadline = Instant::now() + Duration::from_millis(300);
        while Instant::now() < deadline {
            let mut available = 0;
            unsafe {
                if PeekNamedPipe(
                    pipe.as_raw_handle(),
                    null_mut(),
                    0,
                    null_mut(),
                    &mut available,
                    null_mut(),
                ) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                if available > 0 {
                    let mut acknowledgement = 0;
                    let mut read = 0;
                    if ReadFile(
                        pipe.as_raw_handle(),
                        &mut acknowledgement,
                        1,
                        &mut read,
                        null_mut(),
                    ) == 0
                    {
                        return Err(io::Error::last_os_error());
                    }
                    return if read == 1 && acknowledgement == 1 {
                        Ok(())
                    } else {
                        Err(io::Error::other("Tanuki did not accept the event"))
                    };
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        return Err(io::ErrorKind::TimedOut.into());
    }
    unreachable!()
}

pub struct Server {
    pipe: OwnedHandle,
    connected: Cell<Option<Instant>>,
    acknowledged: Cell<bool>,
}

impl Server {
    pub fn bind() -> io::Result<Option<Self>> {
        let (name, sid) = endpoint()?;
        Self::bind_to(&name, &sid)
    }

    fn bind_to(name: &[u16], sid: &str) -> io::Result<Option<Self>> {
        let descriptor = wide(&format!("D:P(A;;GA;;;{sid})"));
        let mut security = null_mut();
        let pipe = unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                descriptor.as_ptr(),
                1,
                &mut security,
                null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: security,
                bInheritHandle: 0,
            };
            let pipe = own_handle(CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_MESSAGE
                    | PIPE_READMODE_MESSAGE
                    | PIPE_NOWAIT
                    | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                1,
                MAX_PACKET as u32 + 1,
                0,
                &attributes,
            ));
            LocalFree(security);
            pipe
        };
        match pipe {
            Ok(pipe) => Ok(Some(Self {
                pipe,
                connected: Cell::new(None),
                acknowledged: Cell::new(false),
            })),
            Err(error) if matches!(error.raw_os_error().map(|code| code as u32),
                Some(ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn messages(&self) -> impl Iterator<Item = Message> + '_ {
        let pipe = self.pipe.as_raw_handle();
        let message = unsafe {
            if self.connected.get().is_none() {
                if ConnectNamedPipe(pipe, null_mut()) == 0 {
                    match io::Error::last_os_error()
                        .raw_os_error()
                        .map(|code| code as u32)
                    {
                        Some(ERROR_PIPE_LISTENING) => return None.into_iter(),
                        Some(ERROR_PIPE_CONNECTED | ERROR_NO_DATA) => {}
                        _ => return None.into_iter(),
                    }
                }
                self.connected.set(Some(Instant::now()));
            }
            let mut bytes = [0; MAX_PACKET + 1];
            let mut read = 0;
            let ok = ReadFile(
                pipe,
                bytes.as_mut_ptr(),
                bytes.len() as u32,
                &mut read,
                null_mut(),
            ) != 0;
            if !ok
                && io::Error::last_os_error().raw_os_error() == Some(ERROR_NO_DATA as i32)
                && self
                    .connected
                    .get()
                    .is_some_and(|since| since.elapsed() < Duration::from_millis(250))
            {
                return None.into_iter();
            }
            if ok && !self.acknowledged.get() {
                let packet = Packet::parse(&bytes[..read as usize]);
                let acknowledgement = u8::from(packet.is_some());
                let mut written = 0;
                WriteFile(pipe, &acknowledgement, 1, &mut written, null_mut());
                self.acknowledged.set(true);
                return packet.map(|packet| packet.message).into_iter();
            }
            DisconnectNamedPipe(pipe);
            self.connected.set(None);
            self.acknowledged.set(false);
            None
        };
        message.into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acknowledged_messages_reopen_the_palette() {
        let scratch = tempfile::tempdir().unwrap();
        let suffix = scratch.path().file_name().unwrap().to_string_lossy();
        let (_, sid) = endpoint().unwrap();
        let name = wide(&format!(r"\\.\pipe\tanuki-test-{sid}-{suffix}"));
        let server = Server::bind_to(&name, &sid).unwrap().unwrap();
        assert!(Server::bind_to(&name, &sid).unwrap().is_none());
        for _ in 0..2 {
            let name = name.clone();
            let sid = sid.clone();
            let sender = std::thread::spawn(move || send_to(Message::OpenPalette, &name, &sid));
            let deadline = Instant::now() + Duration::from_secs(2);
            let received = loop {
                if let Some(message) = server.messages().next() {
                    break message;
                }
                assert!(Instant::now() < deadline, "message was not delivered");
                std::thread::sleep(Duration::from_millis(5));
            };
            assert!(matches!(received, Message::OpenPalette));
            sender.join().unwrap().unwrap();
            assert!(server.messages().next().is_none());
        }
    }
}
