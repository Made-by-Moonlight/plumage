use std::future::{Future, ready};
use std::sync::{Mutex, MutexGuard, PoisonError};

use plumage_client_app::{BrainApi, BrainApiError};
use plumage_client_domain::{BrainView, Found, Freshness, How, Match};
use plumage_kernel::Fault;

use crate::InjectedFault;

#[derive(Debug)]
enum Trouble {
    None,
    Unreachable,
    NotServed,
    Unavailable,
    Garbled,
}

#[derive(Debug)]
struct Held {
    view: BrainView,
    trouble: Trouble,
    searches: Vec<(String, usize)>,
}

#[derive(Debug)]
pub struct FakeBrainApi {
    held: Mutex<Held>,
}

impl FakeBrainApi {
    pub fn new(view: BrainView) -> Self {
        Self {
            held: Mutex::new(Held {
                view,
                trouble: Trouble::None,
                searches: Vec::new(),
            }),
        }
    }

    pub fn empty() -> Self {
        Self::new(BrainView {
            entries: Vec::new(),
            broken: Vec::new(),
            freshness: Freshness::Local,
            limit: 600,
        })
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_unreachable(&self) {
        self.held().trouble = Trouble::Unreachable;
    }

    pub fn set_not_served(&self) {
        self.held().trouble = Trouble::NotServed;
    }

    pub fn set_unavailable(&self) {
        self.held().trouble = Trouble::Unavailable;
    }

    pub fn set_garbled(&self) {
        self.held().trouble = Trouble::Garbled;
    }

    pub fn searches(&self) -> Vec<(String, usize)> {
        self.held().searches.clone()
    }

    fn failure(held: &Held) -> Result<(), BrainApiError> {
        match held.trouble {
            Trouble::None => Ok(()),
            Trouble::Unreachable => Err(BrainApiError::Unreachable(Fault::new(InjectedFault))),
            Trouble::NotServed => Err(BrainApiError::NotServed),
            Trouble::Unavailable => Err(BrainApiError::Unavailable),
            Trouble::Garbled => Err(BrainApiError::BadResponse(Fault::new(InjectedFault))),
        }
    }
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() > 2)
        .map(str::to_lowercase)
        .collect()
}

impl BrainApi for FakeBrainApi {
    fn brain(&self) -> impl Future<Output = Result<BrainView, BrainApiError>> + Send {
        let held = self.held();
        ready(Self::failure(&held).map(|()| held.view.clone()))
    }

    fn search(
        &self,
        query: &str,
        limit: usize,
    ) -> impl Future<Output = Result<Found, BrainApiError>> + Send {
        ready(self.found(query, limit))
    }
}

impl FakeBrainApi {
    fn found(&self, query: &str, limit: usize) -> Result<Found, BrainApiError> {
        let mut held = self.held();
        held.searches.push((query.to_owned(), limit));
        Self::failure(&held)?;
        let asked = words(query);
        let mut scored: Vec<(bool, usize, Match)> = held
            .view
            .entries
            .iter()
            .filter_map(|entry| {
                let own = words(&format!(
                    "{} {} {} {}",
                    entry.name,
                    entry.text,
                    entry
                        .repos
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                    entry
                        .tags
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                ));
                let shared = asked.iter().filter(|word| own.contains(word)).count();
                let exact = entry
                    .repos
                    .iter()
                    .any(|repo| asked.contains(&repo.to_string()))
                    || entry
                        .tags
                        .iter()
                        .any(|tag| asked.contains(&tag.to_string()));
                (shared > 0 || exact).then(|| {
                    (
                        exact,
                        shared,
                        Match {
                            name: entry.name.clone(),
                            how: if exact {
                                How::NamesTheSearch
                            } else {
                                How::Related
                            },
                        },
                    )
                })
            })
            .collect();
        scored.sort_by_key(|(exact, shared, _)| std::cmp::Reverse((*exact, *shared)));
        Ok(Found {
            matches: scored
                .into_iter()
                .take(limit)
                .map(|(_, _, found)| found)
                .collect(),
            by_meaning: false,
        })
    }
}
