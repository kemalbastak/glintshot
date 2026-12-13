mod machine;
mod placement;
mod schedule;
mod version;

pub use machine::UpdaterMachine;
pub use placement::{ManualReason, Placement, PlacementFacts, placement};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: String,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Automatic,
    Button,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadyActivity {
    Checking,
    Downloading { offer: Offer, percent: Option<u8> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadyProblem {
    Check(CheckFailure),
    BadSignature { version: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdaterState {
    Unconfigured,
    Idle,
    CheckFailed {
        reason: CheckFailure,
    },
    SignatureInvalid {
        version: String,
    },
    InstallFailed {
        version: String,
    },
    Checking {
        origin: Origin,
    },
    Available {
        offer: Offer,
    },
    Downloading {
        offer: Offer,
        origin: Origin,
        percent: Option<u8>,
    },
    Ready {
        version: String,
        activity: Option<ReadyActivity>,
        problem: Option<ReadyProblem>,
    },
    Installing {
        version: String,
        then: AfterInstall,
    },
    ManualOnly {
        version: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckFailure {
    Offline,
    Server,
    Invalid,
    Download,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckResult {
    UpToDate,
    Newer { offer: Offer, placement: Placement },
    Failed(CheckFailure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadResult {
    Stored,
    BadSignature,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallEnd {
    Cancelled,
    Busy,
    NotWritable,
    Failed,
    FailedAfterExitWork,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterInstall {
    Restart,
    Exit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RequestRefused {
    #[error("updates are not available in this build")]
    Unconfigured,
    #[error("a capture or an install is running")]
    Busy,
    #[error("the request does not fit the current update state")]
    NotNow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdaterEvent {
    Started,
    TimerFired {
        generation: u64,
    },
    Woke,
    CaptureIdle,
    SettingsChanged {
        auto_check: bool,
        auto_download: bool,
    },
    CheckRequested,
    DownloadRequested,
    InstallRequested,
    QuitConfirmed {
        capture_cancelled: bool,
    },
    Checked {
        transfer: u64,
        result: CheckResult,
    },
    Progress {
        transfer: u64,
        received: u64,
        total: Option<u64>,
    },
    Downloaded {
        transfer: u64,
        result: DownloadResult,
    },
    InstallEnded(InstallEnd),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdaterEffect {
    ArmTimer { generation: u64, after_ms: u64 },
    StoreLastCheck { unix_ms: u64 },
    Check { transfer: u64 },
    Download { transfer: u64, version: String },
    AbortTransfer { transfer: u64 },
    Install { then: AfterInstall },
    DeleteArchive,
    Publish(UpdaterState),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    pub monotonic_ms: u64,
    pub unix_ms: u64,
}
