use crate::{
    Awaited, Decision, DecisionId, DraftItem, Handled, ItemName, Line, PlumeName, ProjectId,
    ProposalId, Prose, QuestionId, Ruling, SentItem, Title, UnixMillis, WorkId,
};

/// What a person is building, with one chat for all of it. It does not fix which repos the work
/// uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: ProjectId,
    pub title: Title,
    pub created_at: UnixMillis,
    /// Set while a person has put the project aside, so that plumes do other projects' work.
    pub suspended: Option<Suspension>,
}

/// A project put aside. Nothing of it starts until it is taken up again, and no clock of its items
/// runs meanwhile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suspension {
    pub by: PlumeName,
    pub at: UnixMillis,
    /// The sessions on its items end at once, their work saved, instead of finishing first.
    pub ends_sessions: bool,
}

/// A time a project was put aside, and who took it up again and when, once somebody did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastSuspension {
    pub suspension: Suspension,
    pub ended: Option<(PlumeName, UnixMillis)>,
}

/// How far a piece of work has come.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WorkState {
    #[default]
    Open,
    Done,
}

/// A piece of work of a project. Every message of the chat is filed under one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    pub id: WorkId,
    pub project: ProjectId,
    /// What the chat shows beside its messages; choosing it shows only that work.
    pub label: Title,
    pub state: WorkState,
    /// The question of a plume that waits for a person's answer, if one does.
    pub waiting: Option<QuestionId>,
    /// Put away: left out of the chat, the work list and the designer's brief until a person asks
    /// for archived work. It keeps its state, question and messages, and can be brought back.
    pub archived: bool,
    /// Set while a person waits for the designer to answer in this work. Saying more moves its
    /// time on; the designer's answer clears it.
    pub awaited: Option<Awaited>,
}

/// Something said in a project's chat, filed under the piece of work it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub work: WorkId,
    pub by: PlumeName,
    pub at: UnixMillis,
    pub text: Prose,
    /// Pictures attached to the message, in the order they were attached.
    pub images: Vec<ChatImage>,
    /// Set on the designer's answer that settled what waited on a person: what it told the
    /// builder. The text of the message then says what happens next.
    pub told: Option<ToldBuilder>,
}

/// The designer settles what waits on a person about one item, once the person decided it in the
/// thread: it answers the item's question, or lets the item go on when builders gave it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settling {
    pub item: ItemName,
    /// The decision in a few words, as a heading.
    pub decided: Line,
    /// The conclusion and its reasons: the answer to the question, or the note the next builder
    /// gets.
    pub told: Prose,
    /// Lines the answer adds to the thread's spec.
    pub lines: Vec<Line>,
}

/// What a person decided in a thread, as the designer passed it on to the builder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToldBuilder {
    /// The decision in a few words, as a heading.
    pub decided: Line,
    /// The conclusion and its reasons, as the builder got them.
    pub told: Prose,
}

/// What a picture is, found from its first bytes and never from its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageKind {
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl ImageKind {
    /// The media type a browser or a harness knows the picture by.
    pub fn media_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
        }
    }

    /// The ending of a file name that holds such a picture.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::Webp => "webp",
        }
    }

    fn of(bytes: &[u8]) -> Option<Self> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            Some(Self::Jpeg)
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            Some(Self::Gif)
        } else if bytes.get(..4) == Some(b"RIFF".as_slice())
            && bytes.get(8..12) == Some(b"WEBP".as_slice())
        {
            Some(Self::Webp)
        } else {
            None
        }
    }
}

/// Why a file cannot be attached to a message as a picture.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ImageError {
    #[error("it is not a PNG, JPEG, GIF or WebP picture")]
    NotAnImage,
    #[error("it is empty")]
    Empty,
    #[error("it is larger than {max} bytes")]
    TooLarge { max: usize },
    #[error("a message can hold at most {max} pictures")]
    TooMany { max: usize },
}

/// A picture attached to a chat message, kept whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatImage {
    pub name: Line,
    pub kind: ImageKind,
    pub bytes: Vec<u8>,
}

impl ChatImage {
    pub const MAX_BYTES: usize = 5 * 1024 * 1024;
    pub const MAX_PER_MESSAGE: usize = 4;

    /// Keeps the bytes as a picture, if they are one of a size that can be sent. `name` is only
    /// what people see; a blank or unusable one becomes `image`.
    pub fn parse(name: &str, bytes: Vec<u8>) -> Result<Self, ImageError> {
        if bytes.is_empty() {
            return Err(ImageError::Empty);
        }
        if bytes.len() > Self::MAX_BYTES {
            return Err(ImageError::TooLarge {
                max: Self::MAX_BYTES,
            });
        }
        let kind = ImageKind::of(&bytes).ok_or(ImageError::NotAnImage)?;
        let name = Line::parse(name)
            .or_else(|_unusable| Line::parse("image"))
            .map_err(|_unusable| ImageError::NotAnImage)?;
        Ok(Self { name, kind, bytes })
    }

    /// The pictures of one message, or why they cannot all be sent.
    pub fn all(images: Vec<Self>) -> Result<Vec<Self>, ImageError> {
        if images.len() > Self::MAX_PER_MESSAGE {
            return Err(ImageError::TooMany {
                max: Self::MAX_PER_MESSAGE,
            });
        }
        Ok(images)
    }
}

/// What a message that holds only pictures says.
pub const PICTURES_ONLY: &str = "(attached pictures)";

/// What the designer does with a thread a person started in the project's main chat: it gives it
/// a title. It never moves a message to another thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatFiling {
    /// The thread is titled with this label.
    New(Title),
}

/// What a designer suggests in the chat of a piece of work. None of it counts until a person
/// accepts it: the decision is then recorded under the person's name, and the drafts go on the
/// board, linked to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatProposal {
    pub id: ProposalId,
    pub by: PlumeName,
    pub at: UnixMillis,
    /// A decision to record. When there is one, every draft carries it out, and is given its id
    /// once it is recorded.
    pub ruling: Option<Ruling>,
    /// Work to draft. Without a ruling, each names a decision the work has.
    pub drafts: Vec<DraftItem>,
    pub handled: Option<Handled>,
}

/// The decisions, proposals and board items of one piece of work, kept with the work and named
/// from its id: `<work>-d1`, `<work>-p1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkIdeas {
    pub work: WorkId,
    /// In the order they were recorded.
    pub decisions: Vec<Decision>,
    /// In the order they were made.
    pub proposals: Vec<ChatProposal>,
    /// On the board, in the order they were sent.
    pub sent: Vec<SentItem>,
}

impl WorkIdeas {
    pub fn none(work: &WorkId) -> Self {
        Self {
            work: work.clone(),
            decisions: Vec::new(),
            proposals: Vec::new(),
            sent: Vec::new(),
        }
    }

    pub fn proposal(&self, id: &ProposalId) -> Option<&ChatProposal> {
        self.proposals.iter().find(|proposal| &proposal.id == id)
    }

    pub fn decision(&self, id: &DecisionId) -> Option<&Decision> {
        self.decisions.iter().find(|decision| &decision.id == id)
    }

    /// The place in `messages` of the chat answer that carried the proposal: the first message
    /// of this work by its author sent at or after it was made. Failing that, the author's last
    /// message of the work, then the last message of the work.
    pub fn answer_index(&self, proposal: &ChatProposal, messages: &[ChatMessage]) -> Option<usize> {
        let of_work = || {
            messages
                .iter()
                .enumerate()
                .filter(|(_, message)| message.work == self.work)
        };
        let by_author = || of_work().filter(|(_, message)| message.by == proposal.by);
        by_author()
            .find(|(_, message)| message.at >= proposal.at)
            .or_else(|| by_author().next_back())
            .or_else(|| of_work().next_back())
            .map(|(index, _)| index)
    }

    /// These ideas with all of `other`'s added after them: its decisions and proposals are
    /// numbered after this work's, and everything that names one of them follows.
    #[must_use]
    pub fn joined(mut self, other: Self) -> Self {
        let decisions = u32::try_from(self.decisions.len()).unwrap_or(u32::MAX);
        let proposals = u32::try_from(self.proposals.len()).unwrap_or(u32::MAX);
        let work = self.work.clone();
        let renumbered =
            |id: &DecisionId| DecisionId::of(&work, id.number().saturating_add(decisions));
        for mut decision in other.decisions {
            decision.id = renumbered(&decision.id);
            self.decisions.push(decision);
        }
        for mut proposal in other.proposals {
            proposal.id = ProposalId::of(&work, proposal.id.number().saturating_add(proposals));
            for draft in &mut proposal.drafts {
                draft.decision = renumbered(&draft.decision);
            }
            self.proposals.push(proposal);
        }
        for mut sent in other.sent {
            sent.draft.decision = renumbered(&sent.draft.decision);
            self.sent.push(sent);
        }
        self
    }

    /// The id the next proposal gets.
    pub fn next_proposal(&self) -> ProposalId {
        let count = u32::try_from(self.proposals.len()).unwrap_or(u32::MAX);
        ProposalId::of(&self.work, count.saturating_add(1))
    }

    /// The id the next decision gets.
    pub fn next_decision(&self) -> DecisionId {
        let count = u32::try_from(self.decisions.len()).unwrap_or(u32::MAX);
        DecisionId::of(&self.work, count.saturating_add(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(by: &str, at: i64) -> ChatMessage {
        ChatMessage {
            work: "tokens".parse().unwrap(),
            by: by.parse().unwrap(),
            at: UnixMillis::new(at),
            text: "hello".parse().unwrap(),
            images: Vec::new(),
            told: None,
        }
    }

    fn proposal(by: &str, at: i64) -> ChatProposal {
        ChatProposal {
            id: "tokens-p1".parse().unwrap(),
            by: by.parse().unwrap(),
            at: UnixMillis::new(at),
            ruling: None,
            drafts: Vec::new(),
            handled: None,
        }
    }

    fn ideas() -> WorkIdeas {
        WorkIdeas::none(&"tokens".parse().unwrap())
    }

    #[test]
    fn finds_the_answer_sent_just_after_the_proposal_was_made() {
        let messages = [
            message("ana", 10),
            message("heron", 20),
            message("ana", 30),
            message("heron", 41),
        ];
        assert_eq!(
            ideas().answer_index(&proposal("heron", 40), &messages),
            Some(3)
        );
        assert_eq!(
            ideas().answer_index(&proposal("heron", 19), &messages),
            Some(1)
        );
    }

    #[test]
    fn skips_follow_up_messages_of_other_people() {
        let messages = [message("heron", 20), message("ana", 30)];
        assert_eq!(
            ideas().answer_index(&proposal("heron", 20), &messages),
            Some(0)
        );
        assert_eq!(
            ideas().answer_index(&proposal("heron", 25), &messages),
            Some(0)
        );
    }

    #[test]
    fn falls_back_to_the_last_message_of_the_work() {
        let messages = [message("ana", 10), message("ana", 20)];
        assert_eq!(
            ideas().answer_index(&proposal("heron", 15), &messages),
            Some(1)
        );
        assert_eq!(ideas().answer_index(&proposal("heron", 15), &[]), None);
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n rest";

    #[test]
    fn a_picture_is_known_by_its_first_bytes() {
        let image = ChatImage::parse("shot.txt", PNG.to_vec()).unwrap();
        assert_eq!(image.kind, ImageKind::Png);
        assert_eq!(image.kind.media_type(), "image/png");
        assert_eq!(image.name.as_str(), "shot.txt");
    }

    #[test]
    fn a_blank_name_becomes_image() {
        let image = ChatImage::parse(" ", PNG.to_vec()).unwrap();
        assert_eq!(image.name.as_str(), "image");
    }

    #[test]
    fn other_files_are_not_pictures() {
        assert_eq!(
            ChatImage::parse("notes.png", b"hello".to_vec()),
            Err(ImageError::NotAnImage)
        );
    }

    #[test]
    fn an_empty_file_is_not_a_picture() {
        assert_eq!(
            ChatImage::parse("a.png", Vec::new()),
            Err(ImageError::Empty)
        );
    }

    #[test]
    fn a_picture_that_is_too_large_is_refused() {
        let mut bytes = PNG.to_vec();
        bytes.resize(ChatImage::MAX_BYTES + 1, 0);
        assert_eq!(
            ChatImage::parse("a.png", bytes),
            Err(ImageError::TooLarge {
                max: ChatImage::MAX_BYTES
            })
        );
    }

    #[test]
    fn a_message_holds_a_few_pictures() {
        let image = ChatImage::parse("a.png", PNG.to_vec()).unwrap();
        let many = vec![image; ChatImage::MAX_PER_MESSAGE + 1];
        assert_eq!(
            ChatImage::all(many),
            Err(ImageError::TooMany {
                max: ChatImage::MAX_PER_MESSAGE
            })
        );
    }
}
