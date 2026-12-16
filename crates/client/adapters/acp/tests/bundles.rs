#[cfg(test)]
mod bundles {
    use std::collections::BTreeSet;
    use std::fs::{read, read_dir, read_to_string};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    use plumage_client_acp::shipped_definitions;
    use serde_json::Value;

    const REGISTRY: &str = "https://registry.npmjs.org/";

    fn folder() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("bundles")
    }

    fn json(file: &Path) -> Value {
        serde_json::from_slice(&read(file).unwrap()).unwrap()
    }

    fn bundles() -> Vec<PathBuf> {
        let entries = read_dir(folder()).unwrap();
        entries.map(|entry| entry.unwrap().path()).collect()
    }

    #[test]
    fn every_bundle_belongs_to_a_definition_and_has_its_programs() {
        let mut named = BTreeSet::new();
        for harness in shipped_definitions().unwrap() {
            let Some(bundle) = harness.bundle else {
                continue;
            };
            assert!(harness.install.ends_with(&format!("/{bundle}")), "{bundle}");
            let here = folder().join(&harness.name);
            assert_eq!(json(&here.join("package.json"))["name"], bundle.as_str());
            for program in [harness.command.as_str(), "login"] {
                let mode = here.join(program).metadata().unwrap().permissions().mode();
                assert_eq!(mode & 0o111, 0o111, "{bundle}: {program}");
            }
            named.insert(here);
        }
        assert_eq!(named, bundles().into_iter().collect());
    }

    #[test]
    fn every_package_is_pinned_comes_from_npm_and_runs_nothing_when_installed() {
        for bundle in bundles() {
            let manifest = json(&bundle.join("package.json"));
            let lock = json(&bundle.join("package-lock.json"));
            let packages = lock["packages"].as_object().unwrap();
            for field in ["name", "version", "dependencies"] {
                assert_eq!(packages[""][field], manifest[field], "{field}");
            }
            for version in manifest["dependencies"].as_object().unwrap().values() {
                let exact = version.as_str().unwrap();
                assert!(exact.starts_with(|first: char| first.is_ascii_digit()));
            }
            for (name, package) in packages.iter().filter(|(name, _)| !name.is_empty()) {
                let from = package["resolved"].as_str().unwrap();
                assert!(from.starts_with(REGISTRY), "{name}: {from}");
                let sum = package["integrity"].as_str().unwrap();
                assert!(sum.starts_with("sha512-"), "{name}: {sum}");
                assert!(package.get("hasInstallScript").is_none(), "{name}");
            }
        }
    }

    #[test]
    fn every_program_is_run_by_the_node_beside_it() {
        for bundle in bundles() {
            let files = read_dir(&bundle)
                .unwrap()
                .map(|entry| entry.unwrap().path());
            for script in files.filter(|file| file.extension().is_none()) {
                let text = read_to_string(&script).unwrap();
                assert!(text.contains("exec \"$here/"), "{}", script.display());
                assert!(!text.contains("PATH"), "{}", script.display());
            }
        }
    }
}
