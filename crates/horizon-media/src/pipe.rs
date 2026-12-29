#![allow(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{
    GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND, SECURITY_IDENTIFICATION,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_NOWAIT,
    PIPE_REJECT_REMOTE_CLIENTS,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{HSTRING, Owned, PWSTR, Result};

use crate::captions::{MAX_FRAME, read_frame, write_caption};

const PATIENCE: Duration = Duration::from_millis(500);
const RETRY: Duration = Duration::from_millis(10);

fn sid_text(sid: PSID) -> Result<String> {
    unsafe {
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(sid, &mut text)?;
        let _free = Owned::new(HLOCAL(text.0.cast()));
        Ok(text.to_string()?)
    }
}

fn user() -> Result<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = Owned::new(token);
        let mut info = [0u64; 32];
        GetTokenInformation(
            *token,
            TokenUser,
            Some(info.as_mut_ptr().cast()),
            size_of_val(&info) as u32,
            &mut 0,
        )?;
        sid_text((*info.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

fn owner(pipe: &File) -> Result<String> {
    unsafe {
        let mut sid = PSID::default();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        GetSecurityInfo(
            HANDLE(pipe.as_raw_handle()),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut sid),
            None,
            None,
            None,
            Some(&mut descriptor),
        )
        .ok()?;
        let _free = Owned::new(HLOCAL(descriptor.0));
        sid_text(sid)
    }
}

fn name(user: &str, suffix: &str) -> String {
    format!(r"\\.\pipe\perforizon-captions-{user}{suffix}")
}

struct Patient<'a>(&'a File, Instant);

impl Read for Patient<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.0.read(into) {
                Ok(0) if Instant::now() < self.1 => sleep(RETRY),
                read => return read,
            }
        }
    }
}

pub struct Server(File);

impl Server {
    pub fn open(suffix: &str) -> Result<Self> {
        let user = user()?;
        let access = HSTRING::from(format!("O:{user}D:P(A;;GA;;;{user})"));
        unsafe {
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &access,
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )?;
            let _free = Owned::new(HLOCAL(descriptor.0));
            let handle = CreateNamedPipeW(
                &HSTRING::from(name(&user, suffix)),
                PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                0,
                2 * MAX_FRAME as u32,
                0,
                Some(&SECURITY_ATTRIBUTES {
                    nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                    lpSecurityDescriptor: descriptor.0,
                    bInheritHandle: false.into(),
                }),
            );
            if handle.is_invalid() {
                return Err(windows::core::Error::from_thread());
            }
            Ok(Self(File::from_raw_handle(handle.0)))
        }
    }

    pub fn next(&self) -> Option<Vec<u8>> {
        let pipe = HANDLE(self.0.as_raw_handle());
        let waiting = unsafe { ConnectNamedPipe(pipe, None) }.err()?.code();
        if waiting != ERROR_PIPE_CONNECTED.to_hresult() && waiting != ERROR_NO_DATA.to_hresult() {
            return None;
        }
        let frame = read_frame(&mut Patient(&self.0, Instant::now() + PATIENCE));
        unsafe {
            let _ = DisconnectNamedPipe(pipe);
            let _ = ConnectNamedPipe(pipe, None);
        }
        frame.ok()
    }
}

pub fn send(text: &str, suffix: &str) -> io::Result<()> {
    let user = user()?;
    let until = Instant::now() + PATIENCE;
    let mut pipe = loop {
        let pipe = OpenOptions::new()
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION.0)
            .open(name(&user, suffix));
        match pipe {
            Err(e)
                if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) && Instant::now() < until =>
            {
                sleep(RETRY)
            }
            pipe => break pipe?,
        }
    };
    if owner(&pipe)? != user {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    write_caption(&mut pipe, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::captions::parse;

    fn receive(server: &Server) -> Option<String> {
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            if let Some(body) = server.next() {
                return parse(&body);
            }
            sleep(RETRY);
        }
        None
    }

    #[test]
    fn the_pipe_carries_captions_and_survives_bad_clients() {
        let suffix = format!("-test-{}", std::process::id());
        assert!(send("nobody", &suffix).is_err());
        let server = Server::open(&suffix).unwrap();
        assert!(Server::open(&suffix).is_err());
        assert_eq!(owner(&server.0).unwrap(), user().unwrap());
        assert!(server.next().is_none());
        for text in ["one", "two", ""] {
            send(text, &suffix).unwrap();
            assert_eq!(receive(&server).as_deref(), Some(text));
        }
        let path = name(&user().unwrap(), &suffix);
        let silent = OpenOptions::new().write(true).open(&path).unwrap();
        assert!(server.next().is_none());
        drop(silent);
        send("after", &suffix).unwrap();
        assert_eq!(receive(&server).as_deref(), Some("after"));
        drop(server);
        assert!(send("closed", &suffix).is_err());
    }
}
