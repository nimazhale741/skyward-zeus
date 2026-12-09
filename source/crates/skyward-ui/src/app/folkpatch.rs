//! FolkPatch's page: what the phone runs, the KernelPatch image its boot
//! patch writes, writing it into the current slot, and its newest APK online.

use super::*;
use skyward_net::folkpatch::Newest;

/// What the phone and FolkPatch's KernelPatch payloads say before anything
/// is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolkPatchStatus {
    /// A boot image of the phone carries KernelPatch, or a record says one
    /// written by this recovery was not restored.
    pub installed: bool,
    /// The stock image this recovery wrote FolkPatch over is still there.
    pub has_backup: bool,
    /// The partition the record's backup came from, with its slot.
    pub backup_target: Option<String>,
    /// The FolkPatch manager's version, where its app is installed, and
    /// otherwise the KernelPatch image's the record holds.
    pub version: Option<String>,
    /// The KernelPatch image the boot image was patched with, as its patch
    /// itself names it; none where it cannot be read.
    pub kpimg: Option<String>,
    /// The KernelPatch image this recovery would write next.
    pub next_kpimg: Option<String>,
    /// The current boot image itself carries a KernelPatch patch.
    pub patched: bool,
    /// The bootloader lets its boot images be written.
    pub unlocked: bool,
    /// The slot whose boot image is written, where the phone has slots.
    pub slot: Option<String>,
    /// The partition FolkPatch would patch on this phone, such as `boot`.
    pub target: String,
    /// The release the payloads carried here come from, which its app is
    /// published as.
    pub release: String,
}

/// How asking GitHub for FolkPatch's newest release has come.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FolkPatchCheck {
    #[default]
    Idle,
    Asking,
    Failed(String),
    Answered(Newest),
}

/// Downloading FolkPatch's newest APK, as its page shows it: how far it has
/// come, how fast, and how it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolkPatchDownloadJob {
    /// None until the download has begun.
    pub progress: Option<Progress>,
    /// Bytes a second.
    pub rate: u64,
    pub outcome: Option<FolkPatchDownloadEnd>,
    /// Stopping was asked for and is under way.
    pub stopping: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolkPatchDownloadEnd {
    /// The APK is saved at this path.
    Saved(String),
    /// The download was stopped; what it downloaded is kept to go on from.
    Stopped,
    Failed(String),
}

/// How writing FolkPatch ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolkPatchEnd {
    Installed { target: String, backup: String },
    Restored { target: String },
    Failed(String),
}

/// Writing FolkPatch, or how it last ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolkPatchJob {
    pub stage: KernelSuStage,
    pub outcome: Option<FolkPatchEnd>,
}

impl App {
    /// What the phone and FolkPatch's payloads say, read as the page opens.
    pub fn set_folkpatch(&mut self, status: Result<FolkPatchStatus, String>) {
        self.state.folkpatch = Some(status);
        // A result already told is not told again when the page comes back.
        if self.state.folkpatch_job.as_ref().is_some_and(|job| job.outcome.is_some()) {
            self.state.folkpatch_job = None;
        }
        self.refresh();
    }

    /// What GitHub answered of FolkPatch's newest release.
    pub fn folkpatch_checked(&mut self, answer: Result<Newest, String>) {
        self.state.folkpatch_check = match answer {
            Ok(newest) => FolkPatchCheck::Answered(newest),
            Err(why) => FolkPatchCheck::Failed(why),
        };
        if self.screen() == Screen::FolkPatch {
            self.refresh();
        }
    }

    /// Downloading FolkPatch's newest APK has begun.
    pub fn folkpatch_download_started(&mut self) {
        self.state.folkpatch_download = Some(FolkPatchDownloadJob { progress: None, rate: 0, outcome: None, stopping: false });
        self.refresh();
    }

    /// How far downloading the APK has come, and how fast it goes, in bytes
    /// a second.
    pub fn folkpatch_download_progress(&mut self, progress: Progress, rate: u64) {
        let job = self.state.folkpatch_download.as_mut().expect("only a download under way moves on");
        job.progress = Some(progress);
        job.rate = rate;
        if self.screen() == Screen::FolkPatch {
            self.refresh();
        }
    }

    /// Downloading the APK has ended, and the page says where it is or why
    /// it is not.
    pub fn folkpatch_download_ended(&mut self, end: FolkPatchDownloadEnd, now: u64) {
        let job = self.state.folkpatch_download.as_mut().expect("only a download under way ends");
        job.stopping = false;
        job.outcome = Some(end);
        self.wake(now);
        self.refresh();
    }

    /// Writing FolkPatch has begun.
    pub fn folkpatch_started(&mut self) {
        self.state.folkpatch_job = Some(FolkPatchJob { stage: KernelSuStage::Preparing, outcome: None });
        self.refresh();
    }

    /// How far writing FolkPatch has come.
    pub fn folkpatch_progress(&mut self, stage: KernelSuStage) {
        let job = self.state.folkpatch_job.get_or_insert(FolkPatchJob { stage, outcome: None });
        if job.outcome.is_none() {
            job.stage = stage;
            self.refresh();
        }
    }

    /// Writing FolkPatch ended, and the page says how.
    pub fn folkpatch_ended(&mut self, end: FolkPatchEnd, now: u64) {
        let job = self.state.folkpatch_job.get_or_insert(FolkPatchJob { stage: KernelSuStage::Checking, outcome: None });
        job.outcome = Some(end);
        self.wake(now);
        self.refresh();
    }

    /// The downloaded APK was taken away, here or in a file manager: the
    /// page offers a fresh download again.
    pub fn folkpatch_apk_deleted(&mut self, now: u64) {
        self.state.folkpatch_download = None;
        self.wake(now);
        self.refresh();
    }

    /// A saved APK a file manager removed is not still saved.
    pub fn forget_missing_folkpatch(&mut self) {
        let missing = self.state.folkpatch_download.as_ref().is_some_and(|job| match &job.outcome {
            Some(FolkPatchDownloadEnd::Saved(path)) => !std::path::Path::new(path).exists(),
            _ => false,
        });
        if missing {
            self.state.folkpatch_download = None;
            self.refresh();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;
    use crate::app::{Confirm, Data, Effect};

    fn status() -> FolkPatchStatus {
        FolkPatchStatus {
            installed: false,
            has_backup: false,
            backup_target: None,
            version: None,
            kpimg: Some("0.13.3".into()),
            next_kpimg: Some("0.13.3".into()),
            patched: false,
            unlocked: true,
            slot: Some("B".into()),
            target: "boot".into(),
            release: "115404".into(),
        }
    }

    fn newest(tag: &str) -> Newest {
        Newest {
            tag: tag.into(),
            asset_name: format!("FolkPatch_{tag}_0123456789_on_main-release.apk"),
            urls: vec![format!(
                "https://github.com/LyraVoid/FolkPatch/releases/download/{tag}/FolkPatch_{tag}_0123456789_on_main-release.apk"
            )],
            size: 23_718_648,
            sha256: Some("9a1b2c3d4e5f60718293a4b5c6d7e8f90123456789abcdef0123456789abcdef".into()),
            kernelpatch: None,
        }
    }

    #[test]
    fn the_page_checks_and_downloads_folkpatch_s_newest_apk() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::FolkPatch, W, H, PPD);
        app.set_folkpatch(Ok(status()));
        app.state.data = Data::Open;
        app.set_wlan(connected("Skyward"));
        assert_eq!(tap(&mut app, &f, &i, Action::CheckFolkPatch), vec![Effect::CheckFolkPatch]);
        assert_eq!(app.state.folkpatch_check, FolkPatchCheck::Asking);
        let newest = newest("115405");
        app.folkpatch_checked(Ok(newest.clone()));
        assert_eq!(tap(&mut app, &f, &i, Action::DownloadFolkPatch), vec![Effect::DownloadFolkPatch(newest.clone())]);
        assert!(app.state.downloading_folkpatch());
        app.folkpatch_download_progress(Progress::Downloading { done: 1_000_000, total: newest.size }, 500_000);
        assert_eq!(app.act(Action::StopFolkPatchDownload, 0), vec![Effect::StopFolkPatchDownload]);
        app.folkpatch_download_ended(FolkPatchDownloadEnd::Saved("/sdcard/Skyward/FolkPatch/FolkPatch_115405_0123456789_on_main-release.apk".into()), 0);
        assert!(!app.state.downloading_folkpatch());
        assert!(app.frame(&f, &i).hits.iter().any(|h| h.action == Action::DownloadFolkPatch), "a saved APK is offered again");
    }

    #[test]
    fn the_page_writes_after_a_slide_and_locks_the_control_while_it_runs() {
        let mut app = App::new(Screen::FolkPatch, W, H, PPD);
        app.set_folkpatch(Ok(status()));
        app.state.data = Data::Open;
        assert_eq!(app.confirmed(Confirm::FolkPatch, 0), vec![Effect::InstallFolkPatch]);
        assert!(app.state.folkpatch_job.is_some());
        assert!(app.confirmed(Confirm::FolkPatch, 0).is_empty(), "the write is not started twice");
    }

    #[test]
    fn a_locked_bootloader_is_refused_before_anything_is_written() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::FolkPatch, W, H, PPD);
        let mut status = status();
        status.unlocked = false;
        app.set_folkpatch(Ok(status));
        app.state.data = Data::Open;
        assert!(tap(&mut app, &f, &i, Action::Confirm(Confirm::FolkPatch)).is_empty());
        assert!(app.state.folkpatch_job.is_none());
    }

    #[test]
    fn another_root_manager_installed_is_refused_before_anything_is_written() {
        let mut app = App::new(Screen::FolkPatch, W, H, PPD);
        app.set_folkpatch(Ok(status()));
        app.set_kernel_su(Ok(KernelSuStatus {
            installed: true,
            has_backup: false,
            backup_target: None,
            version: Some("3.3.1".into()),
            unlocked: true,
            slot: Some("B".into()),
            default: None,
            kmis: Vec::new(),
        }));
        app.state.data = Data::Open;
        assert!(app.confirmed(Confirm::FolkPatch, 0).is_empty());
        assert!(app.state.folkpatch_job.is_none());
    }

    #[test]
    fn writing_reports_its_stages_and_end_without_losing_them() {
        let mut app = App::new(Screen::FolkPatch, W, H, PPD);
        app.folkpatch_started();
        app.folkpatch_progress(KernelSuStage::Patching);
        assert_eq!(app.state.folkpatch_job.as_ref().unwrap().stage, KernelSuStage::Patching);
        app.folkpatch_ended(FolkPatchEnd::Installed { target: "boot".into(), backup: "/data/media/0/Skyward/root/a.img".into() }, 0);
        assert!(matches!(app.state.folkpatch_job.as_ref().unwrap().outcome, Some(FolkPatchEnd::Installed { .. })));
    }
}
