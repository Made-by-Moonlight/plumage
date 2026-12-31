#[cfg(test)]
mod designer {
    use std::process::Command;

    fn as_designer(args: &[&str]) -> (bool, String) {
        let ran = Command::new(env!("CARGO_BIN_EXE_plumage"))
            .args(args)
            .env("PLUMAGE_SERVER", "http://127.0.0.1:9")
            .env("PLUMAGE_DESIGNER", "kite")
            .env("PLUMAGE_ASKED_BY", "tawny")
            .output()
            .unwrap();
        let said = String::from_utf8(ran.stderr).unwrap();
        (ran.status.success(), said)
    }

    #[test]
    fn in_a_designers_session_the_command_refuses_to_claim_or_to_write_as_the_person() {
        let (claimed, said) = as_designer(&["claim", "draft", "--as", "kite"]);
        assert!(!claimed);
        assert!(said.contains("does not claim, submit or judge"), "{said}");
        let (withdrew, said) =
            as_designer(&["withdraw", "draft", "--reason", "Gone.", "--as", "tawny"]);
        assert!(!withdrew);
        assert!(said.contains("leave out --as"), "{said}");
    }
}
