//! What the user asked for. Views only report these; the application decides what happens, which
//! keeps the views free of side effects.

use crate::protocol::FolderTarget;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Select(usize),
    SelectRelative(isize),
    Upload,
    Skip,
    /// Put a skipped or earlier uploaded file back into the queue.
    Restore,
    /// Accept an incomplete upload as done.
    MarkDone,
    Reload,
    ToggleDone,
    OpenSettings,
    SaveSettings,
    CloseSettings,
    Browse(FolderTarget),
    Connect,
    CancelConnect,
    /// Close the password dialog without signing in.
    CancelSignIn,
    ForgetPassword,
    /// Try the stored connection again.
    Retry,
    Disconnect,
    /// Close the window although uploads are running.
    ConfirmClose,
    KeepOpen,
}
