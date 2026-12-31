use plumage_kernel::{Line, PlumeName, TextError};

use crate::{
    AerieCommand, BoardCommand, Command, CurateCommand, GatesCommand, IdeasCommand, ProjectCommand,
    SpecCommand,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Designer {
    pub plume: PlumeName,
    pub asked_by: Option<PlumeName>,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error(
        "a designer does not claim, submit or judge work; plumes do. Tell the person what you \
         found instead"
    )]
    NotItsWork,
    #[error("a designer answers in the chat with `reply`, not by writing in it with this command")]
    ChatThroughReply,
    #[error(
        "a designer's changes are recorded under its own name, for the person who asked; leave \
         out --as"
    )]
    NotAsAnother,
}

impl Designer {
    fn name(&self) -> PlumeName {
        match &self.asked_by {
            Some(person) => self.plume.acting_for(person),
            None => self.plume.clone(),
        }
    }

    fn noted(&self) -> Result<Line, TextError> {
        let asked = match &self.asked_by {
            Some(person) => format!("{person} asked for it in a project's chat"),
            None => "proposed in a project's chat".to_owned(),
        };
        Line::parse(&format!("{asked}; the designer {} added it", self.plume))
    }

    pub fn prepare(&self, command: &mut Command) -> Result<(), Refusal> {
        let name = self.name();
        let fill = |person: &mut Option<PlumeName>| {
            if person.is_some() {
                return Err(Refusal::NotAsAnother);
            }
            *person = Some(name.clone());
            Ok(())
        };
        match command {
            Command::Board(board) => match board {
                BoardCommand::Claim { .. }
                | BoardCommand::Renew { .. }
                | BoardCommand::Release { .. }
                | BoardCommand::Submit { .. }
                | BoardCommand::Done { .. }
                | BoardCommand::ChecksFailed { .. }
                | BoardCommand::Verdict { .. } => Err(Refusal::NotItsWork),
                BoardCommand::Add(args) => {
                    if let (None, Ok(noted)) = (&args.decision, self.noted()) {
                        args.decision = Some(noted);
                    }
                    Ok(())
                }
                BoardCommand::Answer { person, .. } | BoardCommand::MoreContext { person, .. } => {
                    fill(person)
                }
                BoardCommand::Board { .. }
                | BoardCommand::Show { .. }
                | BoardCommand::Questions
                | BoardCommand::Allow { .. }
                | BoardCommand::Prices
                | BoardCommand::Price(_) => Ok(()),
            },
            Command::Curate(curate) => match curate {
                CurateCommand::Withdraw { person, .. } => fill(person),
                CurateCommand::Edit(args) => fill(&mut args.person),
                CurateCommand::Delete { .. } => Ok(()),
            },
            Command::Project(project) => match project {
                ProjectCommand::Say { .. } | ProjectCommand::SayInProject { .. } => {
                    Err(Refusal::ChatThroughReply)
                }
                ProjectCommand::AcceptProposal { person, .. }
                | ProjectCommand::DiscardProposal { person, .. }
                | ProjectCommand::Suspend { person, .. }
                | ProjectCommand::Unsuspend { person, .. }
                | ProjectCommand::SignOff { person, .. } => fill(person),
                ProjectCommand::Spec(spec) => match spec {
                    SpecCommand::Write { person, .. } | SpecCommand::Rewrite { person, .. } => {
                        fill(person)
                    }
                    SpecCommand::BuiltDifferently { .. } => Err(Refusal::NotItsWork),
                    SpecCommand::Show { .. } => Ok(()),
                },
                ProjectCommand::Aerie(aerie) => match aerie {
                    AerieCommand::Show { .. } => Ok(()),
                    AerieCommand::Stop { .. }
                    | AerieCommand::Allow { .. }
                    | AerieCommand::Limit { .. } => Err(Refusal::NotItsWork),
                },
                ProjectCommand::Gates(gates) => match gates {
                    GatesCommand::Add { person, .. }
                    | GatesCommand::Set { person, .. }
                    | GatesCommand::Remove { person, .. }
                    | GatesCommand::Move { person, .. } => fill(person),
                    GatesCommand::List { .. } => Ok(()),
                },
                ProjectCommand::Ideas(ideas) => match ideas {
                    IdeasCommand::Show { .. } => Ok(()),
                    IdeasCommand::Connect { .. }
                    | IdeasCommand::Disconnect { .. }
                    | IdeasCommand::Level { .. } => Err(Refusal::NotItsWork),
                },
                ProjectCommand::Projects { .. }
                | ProjectCommand::Find { .. }
                | ProjectCommand::StartProject { .. }
                | ProjectCommand::Project { .. }
                | ProjectCommand::Design { .. }
                | ProjectCommand::ArchiveWork { .. }
                | ProjectCommand::RestoreWork { .. }
                | ProjectCommand::JoinWork { .. }
                | ProjectCommand::Waits(_)
                | ProjectCommand::RemoveWork { .. }
                | ProjectCommand::RemoveProject { .. } => Ok(()),
            },
            Command::Plume(_) => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::{Designer, Refusal};
    use crate::{
        Args, BoardCommand, Command, CurateCommand, GatesCommand, ProjectCommand, SpecCommand,
    };

    fn kite() -> Designer {
        Designer {
            plume: "kite".parse().unwrap(),
            asked_by: Some("tawny".parse().unwrap()),
        }
    }

    fn command(args: &[&str]) -> Command {
        let parsed = Args::try_parse_from(std::iter::once("plumage").chain(args.iter().copied()));
        parsed.unwrap().command.unwrap()
    }

    #[test]
    fn every_command_parses_beside_the_designers_own_options() {
        use clap::CommandFactory;
        Args::command().debug_assert();
        let spawn = Args::try_parse_from(["plumage", "spawn", "owl", "--harness", "claude"]);
        assert!(
            Args::try_parse_from([
                "plumage",
                "spawn",
                "owl",
                "--harness",
                "claude",
                "--designer"
            ])
            .is_err()
        );
        assert!(matches!(
            spawn.unwrap().command,
            Some(Command::Plume(crate::PlumeCommand::Spawn(_)))
        ));
    }

    #[test]
    fn a_designers_edit_is_recorded_under_its_name_for_the_person_who_asked() {
        let mut edit = command(&["edit", "draft", "--outcome", "It reads well."]);
        kite().prepare(&mut edit).unwrap();
        let Command::Curate(CurateCommand::Edit(args)) = edit else {
            panic!("{edit:?}");
        };
        assert_eq!(args.person.unwrap().as_str(), "kite-for-tawny");
    }

    #[test]
    fn a_designers_spec_lines_are_written_under_its_name_for_the_person_who_asked() {
        for args in [
            vec![
                "spec",
                "write",
                "plumage",
                "tokens",
                "Tokens live a day",
                "--agreed",
                "tokens-d1",
            ],
            vec![
                "spec",
                "rewrite",
                "plumage",
                "tokens-s1",
                "Tokens live an hour",
                "--answered",
                "tokens-build-q1",
            ],
        ] {
            let mut spec = command(&args);
            kite().prepare(&mut spec).unwrap();
            let Command::Project(ProjectCommand::Spec(
                SpecCommand::Write { person, .. } | SpecCommand::Rewrite { person, .. },
            )) = spec
            else {
                panic!("{spec:?}");
            };
            assert_eq!(person.unwrap().as_str(), "kite-for-tawny");
        }
        let mut own = command(&[
            "spec",
            "write",
            "plumage",
            "tokens",
            "Tokens live a day",
            "--agreed",
            "tokens-d1",
            "--as",
            "tawny",
        ]);
        assert_eq!(kite().prepare(&mut own), Err(Refusal::NotAsAnother));
    }

    #[test]
    fn a_designer_reads_a_spec_but_never_says_it_built_something_differently() {
        let mut read = command(&["spec", "show", "plumage", "tokens"]);
        assert_eq!(kite().prepare(&mut read), Ok(()));
        let mut built = command(&[
            "spec",
            "built-differently",
            "plumage",
            "tokens-build",
            "tokens-s1",
            "Tokens live ten minutes",
            "--agreed",
            "tokens-d1",
            "--as",
            "owl",
        ]);
        assert_eq!(kite().prepare(&mut built), Err(Refusal::NotItsWork));
    }

    #[test]
    fn a_spec_line_needs_exactly_one_cause_and_a_built_note_one_settlement() {
        let parse = |args: &[&str]| {
            Args::try_parse_from(std::iter::once("plumage").chain(args.iter().copied()))
        };
        assert!(parse(&["spec", "write", "plumage", "tokens", "Tokens live a day"]).is_err());
        assert!(
            parse(&[
                "spec",
                "write",
                "plumage",
                "tokens",
                "Tokens live a day",
                "--agreed",
                "tokens-d1",
                "--answered",
                "tokens-build-q1",
            ])
            .is_err()
        );
        let built = [
            "spec",
            "built-differently",
            "plumage",
            "tokens-build",
            "tokens-s1",
            "Ten",
            "--as",
            "owl",
        ];
        assert!(parse(&built).is_err());
        let asked = [&built[..], &["--asked", "tokens-build-q1"]].concat();
        assert!(parse(&asked).is_ok());
    }

    #[test]
    fn a_designers_new_item_says_who_asked_for_it_and_who_added_it() {
        let mut add = command(&["add", "draft", "--title", "Write the draft"]);
        kite().prepare(&mut add).unwrap();
        let Command::Board(BoardCommand::Add(args)) = add else {
            panic!("{add:?}");
        };
        assert_eq!(
            args.decision.unwrap().as_str(),
            "tawny asked for it in a project's chat; the designer kite added it"
        );
    }

    #[test]
    fn a_designer_suspends_a_project_under_its_name_for_the_person_who_asked() {
        for args in [
            vec!["suspend", "finch", "--now"],
            vec!["unsuspend", "finch"],
        ] {
            let mut change = command(&args);
            kite().prepare(&mut change).unwrap();
            let Command::Project(
                ProjectCommand::Suspend { person, .. } | ProjectCommand::Unsuspend { person, .. },
            ) = change
            else {
                panic!("{change:?}");
            };
            assert_eq!(person.unwrap().as_str(), "kite-for-tawny", "{args:?}");
        }
    }

    #[test]
    fn a_designers_change_to_the_gates_is_recorded_under_its_name_for_the_person_who_asked() {
        for args in [
            vec!["gates", "add", "careful", "your-approval"],
            vec!["gates", "remove", "careful", "your-approval"],
            vec!["gates", "move", "careful", "your-approval", "4"],
            vec!["gates", "add", "careful", "cost-limit:5.00"],
            vec!["gates", "set", "careful", "cost-limit:8.00"],
        ] {
            let mut change = command(&args);
            kite().prepare(&mut change).unwrap();
            let Command::Project(ProjectCommand::Gates(
                GatesCommand::Add { person, .. }
                | GatesCommand::Set { person, .. }
                | GatesCommand::Remove { person, .. }
                | GatesCommand::Move { person, .. },
            )) = change
            else {
                panic!("{change:?}");
            };
            assert_eq!(person.unwrap().as_str(), "kite-for-tawny", "{args:?}");
        }
    }

    #[test]
    fn a_designer_cannot_say_whose_word_counts_or_how_far_an_idea_goes_and_may_read_them() {
        for args in [
            vec!["ideas", "connect", "shop", "moon/shop"],
            vec!["ideas", "disconnect", "shop"],
            vec!["ideas", "level", "shop", "7", "build-it"],
        ] {
            let mut change = command(&args);
            assert_eq!(
                kite().prepare(&mut change),
                Err(Refusal::NotItsWork),
                "{args:?}"
            );
        }
        let mut show = command(&["ideas", "show", "shop"]);
        assert_eq!(kite().prepare(&mut show), Ok(()));
    }

    #[test]
    fn a_designer_cannot_turn_off_or_allow_what_aerie_does_and_may_read_it() {
        for args in [
            vec!["aerie", "stop", "shop", "answer-questions"],
            vec!["aerie", "allow", "shop", "answer-questions"],
            vec!["aerie", "limit", "shop", "3"],
        ] {
            let mut change = command(&args);
            assert_eq!(
                kite().prepare(&mut change),
                Err(Refusal::NotItsWork),
                "{args:?}"
            );
        }
        let mut show = command(&["aerie", "show", "shop"]);
        assert_eq!(kite().prepare(&mut show), Ok(()));
    }

    #[test]
    fn a_designer_cannot_change_the_gates_as_another_and_may_read_them() {
        let mut as_another = command(&[
            "gates",
            "remove",
            "careful",
            "your-approval",
            "--as",
            "tawny",
        ]);
        assert_eq!(kite().prepare(&mut as_another), Err(Refusal::NotAsAnother));
        let mut list = command(&["gates", "list", "careful"]);
        assert_eq!(kite().prepare(&mut list), Ok(()));
    }

    #[test]
    fn a_designer_never_claims_submits_or_judges_and_never_writes_as_the_person() {
        let refused = [
            (vec!["claim", "draft", "--as", "kite"], Refusal::NotItsWork),
            (
                vec!["submit", "draft", "--as", "kite", "--summary", "Done."],
                Refusal::NotItsWork,
            ),
            (
                vec![
                    "verdict",
                    "draft",
                    "pass",
                    "--as",
                    "kite",
                    "--reasons",
                    "Fine.",
                ],
                Refusal::NotItsWork,
            ),
            (
                vec!["say", "plumage", "Hello.", "--as", "kite"],
                Refusal::ChatThroughReply,
            ),
            (
                vec!["withdraw", "draft", "--reason", "Gone.", "--as", "tawny"],
                Refusal::NotAsAnother,
            ),
            (
                vec!["answer", "draft-q1", "Yes.", "--as", "tawny"],
                Refusal::NotAsAnother,
            ),
        ];
        for (args, refusal) in refused {
            let mut parsed = command(&args);
            assert_eq!(kite().prepare(&mut parsed), Err(refusal), "{args:?}");
        }
    }

    #[test]
    fn a_designer_reads_and_changes_what_features_wait_on() {
        for args in [
            vec!["waits", "show", "shop", "cart"],
            vec!["waits", "add", "shop", "cart", "accounts", "login"],
            vec!["waits", "remove", "shop", "cart", "accounts", "login"],
        ] {
            let mut waits = command(&args);
            assert_eq!(kite().prepare(&mut waits), Ok(()), "{args:?}");
            assert!(
                matches!(waits, Command::Project(ProjectCommand::Waits(_))),
                "{waits:?}"
            );
        }
    }
}
