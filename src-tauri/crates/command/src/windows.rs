use std::{
    io::{self, Read},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Command, Stdio},
    ptr::{null, null_mut},
    thread,
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::{ERROR_BROKEN_PIPE, ERROR_NO_DATA},
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        },
        Pipes::PeekNamedPipe,
        Threading::CREATE_NO_WINDOW,
    },
};

use super::{CustomCommand, MAX_OUTPUT, validate_custom};

pub(super) fn local_ips() -> Result<String, String> {
    let root = std::env::var_os("SystemRoot").ok_or("Windows system directory unavailable")?;
    let output = Command::new(
        std::path::PathBuf::from(root)
            .join("System32")
            .join("ipconfig.exe"),
    )
    .creation_flags(CREATE_NO_WINDOW)
    .stdin(Stdio::null())
    .output()
    .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!("ipconfig exited with {}", output.status));
    }
    let addresses: Vec<_> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_once(": ").map(|(_, value)| value.trim()))
        .filter_map(|address| address.split('%').next())
        .filter_map(|address| address.parse::<std::net::IpAddr>().ok())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if addresses.is_empty() {
        return Ok("No local IP addresses".into());
    }
    Ok(addresses
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n"))
}

fn command_job() -> io::Result<OwnedHandle> {
    let handle = unsafe { CreateJobObjectW(null(), null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if unsafe {
        SetInformationJobObject(
            handle.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of_val(&limits) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(handle)
}

pub fn run_custom(command: &CustomCommand, args: &[String]) -> Result<String, String> {
    validate_custom(std::slice::from_ref(command))?;
    let job = command_job().map_err(|error| error.to_string())?;
    let mut child = Command::new(&command.executable)
        .args(&command.args)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not run {}: {error}", command.executable))?;
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0
        && child.try_wait().is_ok_and(|status| status.is_none())
    {
        let error = io::Error::last_os_error();
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("Could not supervise command: {error}"));
    }
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(command.timeout_ms);
    loop {
        drain(&mut stdout, &mut out, MAX_OUTPUT - err.len())?;
        drain(&mut stderr, &mut err, MAX_OUTPUT - out.len())?;
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            drop(job);
            drain(&mut stdout, &mut out, MAX_OUTPUT - err.len())?;
            drain(&mut stderr, &mut err, MAX_OUTPUT - out.len())?;
            let output = String::from_utf8_lossy(&out);
            let diagnostics = String::from_utf8_lossy(&err);
            let text = match (out.is_empty(), err.is_empty()) {
                (_, true) => output.into_owned(),
                (true, false) => diagnostics.into_owned(),
                (false, false) => format!("{output}\n{diagnostics}"),
            };
            return if status.success() {
                Ok(text)
            } else {
                Err(format!("{status}\n{text}"))
            };
        }
        if Instant::now() >= deadline {
            return Err(format!("/{} timed out", command.name));
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn drain(
    pipe: &mut (impl Read + AsRawHandle),
    bytes: &mut Vec<u8>,
    limit: usize,
) -> Result<(), String> {
    let mut buffer = [0; 4096];
    loop {
        let mut available = 0;
        if unsafe {
            PeekNamedPipe(
                pipe.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                &mut available,
                null_mut(),
            )
        } == 0
        {
            let error = io::Error::last_os_error();
            return match error.raw_os_error().map(|code| code as u32) {
                Some(ERROR_BROKEN_PIPE | ERROR_NO_DATA) => Ok(()),
                _ => Err(error.to_string()),
            };
        }
        if available == 0 {
            return Ok(());
        }
        let count = buffer.len().min(available as usize);
        let read = pipe
            .read(&mut buffer[..count])
            .map_err(|error| error.to_string())?;
        if bytes.len() + read > limit {
            return Err("Command output exceeded 64 KiB".into());
        }
        bytes.extend_from_slice(&buffer[..read]);
    }
}
