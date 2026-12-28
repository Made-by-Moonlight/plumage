use plumage_kernel::IssueRef;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedIssue {
    pub issue: IssueRef,
    pub reading: IssueReading,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IssueReading {
    Found(IssueText),
    Unread(UnreadIssue),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueText {
    pub title: String,
    pub state: String,
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnreadIssue {
    NotFound,
    NoAccess,
    Unavailable,
}
