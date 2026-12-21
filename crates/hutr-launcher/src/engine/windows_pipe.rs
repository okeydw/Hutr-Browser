use anyhow::{ensure, Context, Result};
use std::{
    ffi::OsStr,
    fs::File,
    io, mem,
    os::windows::{
        ffi::OsStrExt,
        io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle},
    },
    process::Command,
    ptr,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT, WAIT_FAILED, WAIT_OBJECT_0},
    System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, InitializeProcThreadAttributeList,
        TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject, CREATE_NO_WINDOW,
        EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
        STARTF_USESTDHANDLES, STARTUPINFOEXW,
    },
};

pub struct Child(OwnedHandle);

impl Child {
    pub(super) fn handle(&self) -> std::os::windows::io::BorrowedHandle<'_> {
        self.0.as_handle()
    }

    pub fn try_wait(&self) -> io::Result<Option<()>> {
        match unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) } {
            WAIT_OBJECT_0 => Ok(Some(())),
            WAIT_FAILED => Err(io::Error::last_os_error()),
            _ => Ok(None),
        }
    }

    pub async fn wait(&mut self) -> io::Result<()> {
        while self.try_wait()?.is_none() {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        Ok(())
    }

    pub async fn kill(&mut self) -> io::Result<()> {
        if self.try_wait()?.is_none() {
            check(unsafe { TerminateProcess(self.0.as_raw_handle(), 1) })?;
            self.wait().await?;
        }
        Ok(())
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        if matches!(self.try_wait(), Ok(None)) {
            unsafe { TerminateProcess(self.0.as_raw_handle(), 1) };
        }
    }
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

struct Attributes(Vec<usize>);

impl Attributes {
    fn new() -> io::Result<Self> {
        let mut bytes = 0;
        unsafe { InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut bytes) };
        if bytes == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut storage = vec![0usize; bytes.div_ceil(mem::size_of::<usize>())];
        check(unsafe {
            InitializeProcThreadAttributeList(storage.as_mut_ptr().cast(), 1, 0, &mut bytes)
        })?;
        Ok(Self(storage))
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) };
    }
}

fn quote(argument: &OsStr, line: &mut Vec<u16>) -> Result<()> {
    const QUOTE: u16 = b'"' as u16;
    const SLASH: u16 = b'\\' as u16;
    line.push(QUOTE);
    let mut slashes = 0;
    for ch in argument.encode_wide() {
        ensure!(ch != 0, "Недопустимый нулевой символ в аргументе Chromium");
        if ch == SLASH {
            slashes += 1;
            continue;
        }
        let count = if ch == QUOTE {
            slashes * 2 + 1
        } else {
            slashes
        };
        line.extend(std::iter::repeat_n(SLASH, count));
        slashes = 0;
        line.push(ch);
    }
    line.extend(std::iter::repeat_n(SLASH, slashes * 2));
    line.push(QUOTE);
    Ok(())
}

pub fn spawn(mut command: Command) -> Result<(Child, File, File)> {
    let (parent_read, child_write) = io::pipe()?;
    let (child_read, parent_write) = io::pipe()?;
    let mut handles = vec![child_read.as_raw_handle(), child_write.as_raw_handle()];
    let stderr = if std::env::var("HUTR_CHROMIUM_DEBUG").as_deref() == Ok("1") {
        Some(io::stderr().as_handle().try_clone_to_owned()?)
    } else {
        None
    };
    if let Some(stderr) = &stderr {
        handles.push(stderr.as_raw_handle());
    }
    let mut attributes = Attributes::new()?;
    for &handle in &handles {
        check(unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) })?;
    }
    let list = attributes.0.as_mut_ptr().cast();
    check(unsafe {
        UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            handles.as_ptr().cast(),
            mem::size_of_val(handles.as_slice()),
            ptr::null_mut(),
            ptr::null(),
        )
    })?;
    command.arg("--remote-debugging-pipe").arg(format!(
        "--remote-debugging-io-pipes={},{}",
        handles[0] as usize as u32, handles[1] as usize as u32
    ));

    let mut startup: STARTUPINFOEXW = unsafe { mem::zeroed() };
    startup.StartupInfo.cb = mem::size_of::<STARTUPINFOEXW>() as u32;
    startup.lpAttributeList = list;
    if let Some(stderr) = &stderr {
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdError = stderr.as_raw_handle();
    }
    let mut process: PROCESS_INFORMATION = unsafe { mem::zeroed() };
    let executable: Vec<_> = command.get_program().encode_wide().chain([0]).collect();
    let mut line = Vec::new();
    quote(command.get_program(), &mut line)?;
    for arg in command.get_args() {
        line.push(b' ' as u16);
        quote(arg, &mut line)?;
    }
    line.push(0);
    check(unsafe {
        CreateProcessW(
            executable.as_ptr(),
            line.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW,
            ptr::null(),
            ptr::null(),
            &startup.StartupInfo,
            &mut process,
        )
    })
    .context("Не удалось запустить Chromium")?;
    drop(unsafe { OwnedHandle::from_raw_handle(process.hThread) });
    let child = Child(unsafe { OwnedHandle::from_raw_handle(process.hProcess) });
    Ok((
        child,
        File::from(OwnedHandle::from(parent_read)),
        File::from(OwnedHandle::from(parent_write)),
    ))
}
