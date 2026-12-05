//! What the user asked for. Views only report these; the application decides what happens, which
//! keeps the views free of side effects.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Select(usize),
    SelectRelative(isize),
    Upload,
    Skip,
    /// Put a skipped file back into the queue.
    Restore,
    Reload,
    OpenSettings,
    SaveSettings,
    CloseSettings,
    BrowseSourceFolder,
    BrowseUploadedFolder,
    Connect,
    Disconnect,
}
