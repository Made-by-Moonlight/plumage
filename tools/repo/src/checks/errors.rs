use std::collections::BTreeSet;

use proc_macro2::{TokenStream, TokenTree};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Attribute, ExprMethodCall, Field, GenericArgument, ItemEnum, ItemFn, ItemMod, Macro, Meta,
    Path, PathArguments, Type, TypeParamBound, TypePath,
};

use crate::config::Tag;
use crate::error::RepoError;
use crate::repo::{Repo, has_extension};
use crate::violation::Violation;

#[derive(Debug, Default, Clone, Copy)]
pub struct Scope {
    pub collect_error_enums: bool,
    pub from_attr_banned: bool,
    pub box_dyn_error_allowed: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ErrorVariant {
    pub location: String,
    pub path: String,
}

#[derive(Debug, Default)]
pub struct FileReport {
    pub violations: Vec<Violation>,
    pub error_variants: Vec<ErrorVariant>,
    pub test_paths: BTreeSet<String>,
}

pub fn run(repo: &Repo) -> Result<Vec<Violation>, RepoError> {
    let mut violations = Vec::new();
    let mut variants = Vec::new();
    let mut test_paths = BTreeSet::new();

    for file in repo
        .files
        .iter()
        .filter(|file| has_extension(file, "rs") && !repo.rules.generated.covers(file))
    {
        let Some(package) = repo.package_of_file(file) else {
            continue;
        };
        let kind = repo.kind_of_dir(&package.dir);
        let in_package = file
            .strip_prefix(&format!("{}/", package.dir))
            .unwrap_or(file);
        let scope = Scope {
            collect_error_enums: kind.is_some_and(|kind| kind.has(Tag::ErrorEnumsTested))
                && in_package.starts_with("src/"),
            from_attr_banned: kind.is_some_and(|kind| kind.has(Tag::FromAttrBanned)),
            box_dyn_error_allowed: repo
                .rules
                .errors
                .box_dyn_error_allowed_in
                .iter()
                .any(|allowed| allowed == file),
        };
        let whole_file_is_test =
            in_package.starts_with("tests/") || in_package.starts_with("benches/");
        let report = check_source(file, &repo.read(file)?, scope, whole_file_is_test);
        violations.extend(report.violations);
        variants.extend(report.error_variants);
        test_paths.extend(report.test_paths);
    }

    violations.extend(
        variants
            .into_iter()
            .filter(|variant| !test_paths.contains(&variant.path))
            .map(|variant| {
                Violation::new(
                    "errors",
                    variant.location,
                    format!("error variant `{}` is never constructed or matched in a test", variant.path),
                    format!(
                        "Add a test that triggers this error and asserts on `{}` using that qualified path. If nothing can trigger it, delete the variant.",
                        variant.path
                    ),
                )
            }),
    );
    Ok(violations)
}

pub fn check_source(
    file: &str,
    source: &str,
    scope: Scope,
    whole_file_is_test: bool,
) -> FileReport {
    let mut report = FileReport::default();
    match syn::parse_file(source) {
        Ok(ast) => {
            let mut visitor = Visitor {
                file,
                scope,
                in_test: whole_file_is_test,
                report: &mut report,
            };
            visitor.visit_file(&ast);
        }
        Err(error) => report.violations.push(Violation::new(
            "errors",
            format!("{file}:{}", error.span().start().line),
            format!("could not parse: {error}"),
            "Fix the syntax error; `cargo check` will show it too.",
        )),
    }
    report
}

struct Visitor<'a> {
    file: &'a str,
    scope: Scope,
    in_test: bool,
    report: &'a mut FileReport,
}

impl Visitor<'_> {
    fn flag(&mut self, line: usize, problem: String, fix: &str) {
        self.report.violations.push(Violation::new(
            "errors",
            format!("{}:{line}", self.file),
            problem,
            fix,
        ));
    }

    fn with_test_scope(&mut self, is_test: bool, walk: impl FnOnce(&mut Self)) {
        let outer = self.in_test;
        self.in_test = outer || is_test;
        walk(self);
        self.in_test = outer;
    }
}

impl<'ast> Visit<'ast> for Visitor<'_> {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        self.with_test_scope(is_cfg_test(&node.attrs), |this| {
            visit::visit_item_mod(this, node);
        });
    }

    fn visit_item_fn(&mut self, node: &'ast ItemFn) {
        self.with_test_scope(is_test_fn(&node.attrs), |this| {
            visit::visit_item_fn(this, node);
        });
    }

    fn visit_attribute(&mut self, node: &'ast Attribute) {
        if node.path().is_ident("allow") || node.path().is_ident("expect") {
            self.flag(
                node.span().start().line,
                "lint suppression attribute".to_owned(),
                "Fix the code the lint points at. Lint levels live only in the root Cargo.toml [workspace.lints]; change them there if a lint is wrong for the whole repo.",
            );
        }
        visit::visit_attribute(self, node);
    }

    fn visit_type_path(&mut self, node: &'ast TypePath) {
        if !self.scope.box_dyn_error_allowed && is_box_dyn_error(node) {
            self.flag(
                node.span().start().line,
                "`Box<dyn Error>` erases which errors can happen".to_owned(),
                "Return a thiserror enum with one variant per failure. For infrastructure failures nobody can act on, use a variant holding `plumage_kernel::Fault`.",
            );
        }
        if let Some(error_type) = stringly_result_error(node) {
            self.flag(
                node.span().start().line,
                format!("`Result<_, {error_type}>` gives callers nothing to match on"),
                "Define a thiserror enum with one variant per failure the caller can act on.",
            );
        }
        visit::visit_type_path(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        if !self.in_test && node.method == "ok" && node.args.is_empty() {
            self.flag(
                node.method.span().start().line,
                "`.ok()` throws the error away".to_owned(),
                "Match on the error and handle or map each case. If absence is a normal outcome, make the port return `Option` instead of an error.",
            );
        }
        visit::visit_expr_method_call(self, node);
    }

    fn visit_field(&mut self, node: &'ast Field) {
        if self.scope.from_attr_banned && node.attrs.iter().any(|attr| attr.path().is_ident("from"))
        {
            self.flag(
                node.span().start().line,
                "`#[from]` converts vendor errors implicitly through `?`".to_owned(),
                "Use `#[source]` and an explicit `.map_err(...)` that picks the port or use-case variant on purpose.",
            );
        }
        visit::visit_field(self, node);
    }

    fn visit_item_enum(&mut self, node: &'ast ItemEnum) {
        if self.scope.collect_error_enums && !self.in_test && derives_error(&node.attrs) {
            for variant in &node.variants {
                self.report.error_variants.push(ErrorVariant {
                    location: format!("{}:{}", self.file, variant.span().start().line),
                    path: format!("{}::{}", node.ident, variant.ident),
                });
            }
        }
        visit::visit_item_enum(self, node);
    }

    fn visit_macro(&mut self, node: &'ast Macro) {
        if self.in_test {
            self.report
                .test_paths
                .extend(qualified_pairs_in_tokens(node.tokens.clone()));
        }
        visit::visit_macro(self, node);
    }

    fn visit_path(&mut self, node: &'ast Path) {
        if self.in_test {
            let segments: Vec<String> = node.segments.iter().map(|s| s.ident.to_string()).collect();
            for pair in segments.windows(2) {
                if let [enum_name, variant] = pair {
                    self.report
                        .test_paths
                        .insert(format!("{enum_name}::{variant}"));
                }
            }
        }
        visit::visit_path(self, node);
    }
}

fn qualified_pairs_in_tokens(tokens: TokenStream) -> Vec<String> {
    let mut pairs = Vec::new();
    let mut window: Vec<TokenTree> = Vec::new();
    for token in tokens {
        if let TokenTree::Group(group) = &token {
            pairs.extend(qualified_pairs_in_tokens(group.stream()));
        }
        window.push(token);
        if window.len() > 4 {
            window.remove(0);
        }
        if let [
            TokenTree::Ident(left),
            TokenTree::Punct(first),
            TokenTree::Punct(second),
            TokenTree::Ident(right),
        ] = window.as_slice()
            && first.as_char() == ':'
            && second.as_char() == ':'
        {
            pairs.push(format!("{left}::{right}"));
        }
    }
    pairs
}

fn is_cfg_test(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && matches!(&attr.meta, Meta::List(list) if list.tokens.to_string() == "test")
    })
}

fn is_test_fn(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "test")
    })
}

fn derives_error(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("derive")
            && matches!(&attr.meta, Meta::List(list)
                if list.tokens.to_string().split(',').any(|item| item.trim().ends_with("Error")))
    })
}

fn last_segment_generics(node: &TypePath, name: &str) -> Option<Vec<Type>> {
    let last = node
        .path
        .segments
        .last()
        .filter(|segment| segment.ident == name)?;
    let PathArguments::AngleBracketed(arguments) = &last.arguments else {
        return None;
    };
    Some(
        arguments
            .args
            .iter()
            .filter_map(|argument| {
                if let GenericArgument::Type(ty) = argument {
                    Some(ty.clone())
                } else {
                    None
                }
            })
            .collect(),
    )
}

fn is_box_dyn_error(node: &TypePath) -> bool {
    last_segment_generics(node, "Box").is_some_and(|types| {
        types.iter().any(|ty| {
            matches!(ty, Type::TraitObject(object) if object.bounds.iter().any(|bound| {
                matches!(bound, TypeParamBound::Trait(t)
                    if t.path.segments.last().is_some_and(|s| s.ident == "Error"))
            }))
        })
    })
}

fn stringly_result_error(node: &TypePath) -> Option<&'static str> {
    let types = last_segment_generics(node, "Result")?;
    let [_, error] = types.as_slice() else {
        return None;
    };
    let is_named = |ty: &Type, name: &str| matches!(ty, Type::Path(path) if path.path.segments.last().is_some_and(|s| s.ident == name));
    if is_named(error, "String") {
        Some("String")
    } else if matches!(error, Type::Reference(reference) if is_named(&reference.elem, "str")) {
        Some("&str")
    } else if matches!(error, Type::Tuple(tuple) if tuple.elems.is_empty()) {
        Some("()")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{Scope, check_source};

    fn problems(source: &str, scope: Scope) -> Vec<String> {
        check_source("f.rs", source, scope, false)
            .violations
            .into_iter()
            .map(|violation| violation.problem)
            .collect()
    }

    #[test]
    fn flags_erased_and_stringly_errors() {
        let source = "fn a() -> Result<(), Box<dyn std::error::Error + Send>> { todo() }\nfn b() -> Result<u8, String> { todo() }\nfn c() -> Result<u8, ()> { todo() }\nfn d() -> Result<u8, &'static str> { todo() }";
        assert_eq!(problems(source, Scope::default()).len(), 4);
    }

    #[test]
    fn allows_box_dyn_error_only_where_configured() {
        let source = "struct Fault(Box<dyn Error + Send + Sync>);";
        let allowed = Scope {
            box_dyn_error_allowed: true,
            ..Scope::default()
        };
        assert_eq!(problems(source, allowed), Vec::<String>::new());
        assert_eq!(problems(source, Scope::default()).len(), 1);
    }

    #[test]
    fn flags_discarded_errors_outside_tests_only() {
        let source = "fn a() { let _x = f().ok(); }\n#[cfg(test)]\nmod tests { fn b() { let _x = f().ok(); } }";
        assert_eq!(
            problems(source, Scope::default()),
            vec!["`.ok()` throws the error away"]
        );
    }

    #[test]
    fn flags_lint_suppressions() {
        let source = "#[allow(clippy::unwrap_used)]\nfn a() {}\n#[expect(dead_code)]\nfn b() {}";
        assert_eq!(problems(source, Scope::default()).len(), 2);
    }

    #[test]
    fn flags_from_attributes_only_where_banned() {
        let source = "#[derive(Debug, thiserror::Error)]\nenum E { #[error(\"x\")] Db(#[from] sqlx::Error) }";
        let banned = Scope {
            from_attr_banned: true,
            ..Scope::default()
        };
        assert_eq!(problems(source, banned).len(), 1);
        assert_eq!(problems(source, Scope::default()), Vec::<String>::new());
    }

    #[test]
    fn collects_error_variants_and_test_references() {
        let source = "#[derive(Debug, Error)]\nenum HandleError { Empty, TooLong { max: usize } }\n#[cfg(test)]\nmod tests { fn t() { assert!(matches!(parse(\"\"), Err(HandleError::Empty))); } }";
        let scope = Scope {
            collect_error_enums: true,
            ..Scope::default()
        };
        let report = check_source("f.rs", source, scope, false);

        let variants: Vec<&str> = report
            .error_variants
            .iter()
            .map(|v| v.path.as_str())
            .collect();
        assert_eq!(variants, vec!["HandleError::Empty", "HandleError::TooLong"]);
        assert!(report.test_paths.contains("HandleError::Empty"));
        assert!(!report.test_paths.contains("HandleError::TooLong"));
    }
}
