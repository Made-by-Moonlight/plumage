#[cfg(test)]
mod designs_shown {
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{ProjectApi, show_designs};
    use plumage_client_testing::{FakeClock, FakeProjectApi};
    use plumage_kernel::{
        ChatImage, DesignPreview, Line, PlumeName, Preview, PreviewFailure, Project, ProjectId,
        Prose, Title, UnixMillis,
    };

    const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

    fn project() -> ProjectId {
        ProjectId::parse("plumage").unwrap()
    }

    fn name(raw: &str) -> Line {
        Line::parse(raw).unwrap()
    }

    fn owl() -> PlumeName {
        PlumeName::parse("designer-for-owl").unwrap()
    }

    fn served() -> FakeProjectApi {
        let clock = FakeClock::at(UnixMillis::new(1_000));
        FakeProjectApi::new(&clock, Duration::from_mins(5)).with_project(Project {
            id: project(),
            title: Title::parse("Plumage").unwrap(),
            created_at: UnixMillis::new(0),
            suspended: None,
        })
    }

    #[test]
    fn every_version_is_shown_with_what_was_made_of_it() {
        let api = served();
        api.add_design(&project(), &name("board"), "<p>one</p>", &owl());
        api.add_design(&project(), &name("board"), "<p>two</p>", &owl());
        let picture = ChatImage::parse("board.png", PNG.to_vec()).unwrap();
        let failure = PreviewFailure::new(&project(), &name("board"), 2, "no browser");
        block_on(async {
            api.keep_design_preview(
                &project(),
                &DesignPreview {
                    name: name("board"),
                    version: 1,
                    preview: Preview::Picture(picture.clone()),
                },
            )
            .await
            .unwrap();
            api.keep_design_preview(
                &project(),
                &DesignPreview {
                    name: name("board"),
                    version: 2,
                    preview: Preview::Failed(failure.clone()),
                },
            )
            .await
            .unwrap();
        });

        let shown = block_on(show_designs(&api, &project())).unwrap();

        assert_eq!(shown.len(), 2);
        assert_eq!(shown[0].version.version, 1);
        assert_eq!(shown[0].preview, Some(Preview::Picture(picture)));
        assert_eq!(shown[1].version.version, 2);
        assert_eq!(shown[1].preview, Some(Preview::Failed(failure)));
    }

    #[test]
    fn a_version_nobody_drew_yet_has_no_preview() {
        let api = served();
        api.add_design(&project(), &name("board"), "<p>one</p>", &owl());

        let shown = block_on(show_designs(&api, &project())).unwrap();

        assert_eq!(shown[0].preview, None);
    }

    #[test]
    fn only_the_version_a_person_signed_off_shows_it_and_a_designer_is_refused() {
        let api = served();
        api.add_design(&project(), &name("board"), "<p>one</p>", &owl());
        api.add_design(&project(), &name("board"), "<p>two</p>", &owl());
        let tawny = PlumeName::parse("tawny").unwrap();

        let refused = block_on(api.sign_off_design(&project(), &name("board"), Some(1), &owl()));
        assert!(matches!(
            refused,
            Err(plumage_client_app::ProjectApiError::NotAPerson { .. })
        ));
        block_on(api.sign_off_design(&project(), &name("board"), None, &tawny)).unwrap();
        let shown = block_on(show_designs(&api, &project())).unwrap();

        assert_eq!(shown[0].sign_off, None);
        let signed = shown[1].sign_off.as_ref().unwrap();
        assert_eq!((signed.version, signed.by.clone()), (2, tawny.clone()));

        block_on(api.sign_off_design(&project(), &name("board"), Some(1), &tawny)).unwrap();
        let shown = block_on(show_designs(&api, &project())).unwrap();
        assert!(shown[0].sign_off.is_some());
        assert_eq!(shown[1].sign_off, None);
    }

    #[test]
    fn a_version_belongs_to_the_reply_that_made_it() {
        let api = served();
        api.add_design(&project(), &name("board"), "<p>one</p>", &owl());
        let shown = block_on(show_designs(&api, &project())).unwrap();
        let reply = |by: &PlumeName, at: i64| plumage_kernel::ChatMessage {
            work: plumage_kernel::WorkId::parse("alpha").unwrap(),
            by: by.clone(),
            at: UnixMillis::new(at),
            text: Prose::parse("here").unwrap(),
            images: Vec::new(),
            told: None,
        };

        assert!(shown[0].made_in(&reply(&owl(), 1_000)));
        assert!(!shown[0].made_in(&reply(&owl(), 2_000)));
        assert!(!shown[0].made_in(&reply(&PlumeName::parse("someone").unwrap(), 1_000)));
    }
}
