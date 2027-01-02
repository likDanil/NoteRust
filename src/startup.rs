use std::time::Instant;
#[cfg(windows)]
use std::time::SystemTime;

pub(super) struct Trace {
    #[cfg(windows)]
    entered: SystemTime,
    last: Instant,
    stages: Vec<(&'static str, u128)>,
}

impl Trace {
    pub fn new() -> Self {
        Self {
            #[cfg(windows)]
            entered: SystemTime::now(),
            last: Instant::now(),
            stages: Vec::with_capacity(9),
        }
    }

    pub fn mark(&mut self, stage: &'static str) {
        let now = Instant::now();
        self.stages.push((stage, (now - self.last).as_millis()));
        self.last = now;
    }

    pub fn save(self) {
        use std::{fmt::Write, fs};

        let Some(dir) = dirs::data_local_dir() else {
            return;
        };
        let dir = dir.join("NoteRust");
        let mut report = format!("NoteRust {} (ms)\n", crate::update::VERSION);
        #[cfg(windows)]
        if let Some(ms) = before_main(self.entered) {
            let _ = writeln!(report, "before_main={ms}");
        }
        for (stage, ms) in self.stages {
            let _ = writeln!(report, "{stage}={ms}");
        }
        if fs::create_dir_all(&dir).is_ok() {
            let _ = fs::write(dir.join("startup.log"), report);
        }
    }
}

#[cfg(windows)]
fn before_main(entered: SystemTime) -> Option<u128> {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentProcess, GetProcessTimes},
    };

    let mut created = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // The current process pseudo-handle is valid for this call and needs no close.
    unsafe {
        if GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exit,
            &mut kernel,
            &mut user,
        ) == 0
        {
            return None;
        }
    }
    // FILETIME counts 100 ns ticks since 1601.
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    let unix_ticks = ticks.checked_sub(116_444_736_000_000_000)?;
    let elapsed = entered.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    elapsed
        .as_millis()
        .checked_sub(u128::from(unix_ticks / 10_000))
}
