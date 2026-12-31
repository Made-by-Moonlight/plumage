use plumage_client_app::{
    BrainActions, BrainEntry, BrainFilter, BrainFreshness, BrainHow, BrainLayout, BrainRow,
    BrainScope, BrainView, ClusterBy, DEFAULT_HOPS, EntryKind, LoadBrainError, SearchEntriesError,
    age_label, build_graph,
};
use plumage_kernel::{EntryName, UnixMillis};

use super::{BoardClient, runtime};
use crate::brain_state::BrainState;

const TICKS_PER_CALL: usize = 2;

pub enum BrainProblem {
    NoBrain,
    RuntimeUnavailable,
    ServerUnreachable,
    BrainUnavailable,
    ServerMisbehaved,
}

pub struct BrainFailure {
    pub problem: BrainProblem,
}

fn failed(problem: BrainProblem) -> BrainFailure {
    BrainFailure { problem }
}

fn load_failure(error: &LoadBrainError) -> BrainFailure {
    failed(match error {
        LoadBrainError::ServerUnreachable(_) => BrainProblem::ServerUnreachable,
        LoadBrainError::NoBrain => BrainProblem::NoBrain,
        LoadBrainError::BrainUnavailable => BrainProblem::BrainUnavailable,
        LoadBrainError::ServerMisbehaved(_) => BrainProblem::ServerMisbehaved,
    })
}

fn search_failure(error: &SearchEntriesError) -> BrainFailure {
    failed(match error {
        SearchEntriesError::ServerUnreachable(_) => BrainProblem::ServerUnreachable,
        SearchEntriesError::NoBrain => BrainProblem::NoBrain,
        SearchEntriesError::BrainUnavailable => BrainProblem::BrainUnavailable,
        SearchEntriesError::ServerMisbehaved(_) => BrainProblem::ServerMisbehaved,
    })
}

#[derive(Clone, Copy, PartialEq)]
pub enum BrainKind {
    Decision,
    Feature,
    Lesson,
    Repo,
}

fn kind_dto(kind: EntryKind) -> BrainKind {
    match kind {
        EntryKind::Decision => BrainKind::Decision,
        EntryKind::Feature => BrainKind::Feature,
        EntryKind::Lesson => BrainKind::Lesson,
        EntryKind::Repo => BrainKind::Repo,
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum BrainFilterChoice {
    All,
    Decisions,
    Features,
    Lessons,
    Repos,
    Stale,
    Flagged,
}

impl BrainFilterChoice {
    fn filter(self) -> BrainFilter {
        match self {
            Self::All => BrainFilter::All,
            Self::Decisions => BrainFilter::Kind(EntryKind::Decision),
            Self::Features => BrainFilter::Kind(EntryKind::Feature),
            Self::Lessons => BrainFilter::Kind(EntryKind::Lesson),
            Self::Repos => BrainFilter::Kind(EntryKind::Repo),
            Self::Stale => BrainFilter::Stale,
            Self::Flagged => BrainFilter::Flagged,
        }
    }

    const EVERY: [Self; 7] = [
        Self::All,
        Self::Decisions,
        Self::Features,
        Self::Lessons,
        Self::Repos,
        Self::Stale,
        Self::Flagged,
    ];
}

pub struct BrainLinkDto {
    pub name: String,
    pub title: String,
    pub held: bool,
}

pub struct BrainEntryDto {
    pub name: String,
    pub title: String,
    pub kind: BrainKind,
    pub text: String,
    pub size: u32,
    pub repos: Vec<String>,
    pub paths: Vec<String>,
    pub tags: Vec<String>,
    pub links: Vec<BrainLinkDto>,
    pub confirmed_at: String,
    pub stale: bool,
    pub flag: Option<String>,
}

pub struct BrokenPageDto {
    pub name: String,
    pub title: String,
    pub problem: String,
}

pub struct BrainCountDto {
    pub filter: BrainFilterChoice,
    pub count: u32,
}

pub struct BrainDto {
    pub entries: Vec<BrainEntryDto>,
    pub broken: Vec<BrokenPageDto>,
    pub counts: Vec<BrainCountDto>,
    pub repos: u32,
    pub stale: u32,
    pub flagged: u32,
    pub freshness: String,
    pub limit: u32,
    pub changed: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum RowHow {
    NamesTheSearch,
    Related,
}

pub struct BrainRowDto {
    pub name: String,
    pub how: Option<RowHow>,
    pub broken: bool,
}

pub struct BrainListDto {
    pub rows: Vec<BrainRowDto>,
    pub by_meaning: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum GraphScope {
    Neighbourhood,
    Clusters,
    Everything,
}

#[derive(Clone, Copy, PartialEq)]
pub enum GraphClusterBy {
    Repo,
    Tag,
}

pub struct GraphNodeDto {
    pub name: String,
    pub title: String,
    pub kind: BrainKind,
    pub radius: f32,
    pub links: u32,
    pub group: Option<u32>,
}

pub struct GraphEdgeDto {
    pub from: u32,
    pub to: u32,
    pub shared: bool,
}

pub struct GraphDto {
    pub nodes: Vec<GraphNodeDto>,
    pub edges: Vec<GraphEdgeDto>,
    pub groups: Vec<String>,
    pub width: f32,
    pub height: f32,
    pub positions: Vec<f32>,
}

pub struct GraphFrameDto {
    pub positions: Vec<f32>,
    pub settled: bool,
}

fn title_of(name: &EntryName) -> String {
    let words = name.as_str().replace('-', " ");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

fn freshness_words(freshness: BrainFreshness) -> String {
    match freshness {
        BrainFreshness::Local => "kept in a local folder".to_owned(),
        BrainFreshness::NeverSynced => "not synced yet".to_owned(),
        BrainFreshness::Synced { ago } => {
            let ms = i64::try_from(ago.as_millis()).unwrap_or(i64::MAX);
            format!(
                "synced {} ago",
                age_label(UnixMillis::new(ms), UnixMillis::new(0))
            )
        }
    }
}

fn entry_dto(view: &BrainView, entry: &BrainEntry) -> BrainEntryDto {
    BrainEntryDto {
        name: entry.name.to_string(),
        title: entry.title(),
        kind: kind_dto(entry.kind),
        text: entry.text.clone(),
        size: count(entry.size()),
        repos: entry.repos.iter().map(ToString::to_string).collect(),
        paths: entry.paths.iter().map(ToString::to_string).collect(),
        tags: entry.tags.iter().map(ToString::to_string).collect(),
        links: entry
            .links
            .iter()
            .map(|link| BrainLinkDto {
                name: link.to_string(),
                title: title_of(link),
                held: view.entry(link).is_some(),
            })
            .collect(),
        confirmed_at: entry
            .confirmed_at
            .as_ref()
            .map_or_else(Default::default, |commit| {
                commit.to_string().chars().take(7).collect()
            }),
        stale: entry.stale,
        flag: entry
            .over_limit
            .then(|| format!("over the limit: {} of {}", entry.size(), view.limit)),
    }
}

fn brain_dto(view: &BrainView, changed: bool) -> BrainDto {
    BrainDto {
        entries: view
            .entries
            .iter()
            .map(|entry| entry_dto(view, entry))
            .collect(),
        broken: view
            .broken
            .iter()
            .map(|page| BrokenPageDto {
                name: page.name.to_string(),
                title: title_of(&page.name),
                problem: page.problem.clone(),
            })
            .collect(),
        counts: BrainFilterChoice::EVERY
            .iter()
            .map(|choice| BrainCountDto {
                filter: *choice,
                count: count(view.count(choice.filter())),
            })
            .collect(),
        repos: count(view.repos()),
        stale: count(view.count(BrainFilter::Stale)),
        flagged: count(view.count(BrainFilter::Flagged)),
        freshness: freshness_words(view.freshness),
        limit: count(view.limit),
        changed,
    }
}

fn row_dto(row: &BrainRow) -> BrainRowDto {
    BrainRowDto {
        name: row.name.to_string(),
        how: row.how.map(|how| match how {
            BrainHow::NamesTheSearch => RowHow::NamesTheSearch,
            BrainHow::Related => RowHow::Related,
        }),
        broken: row.broken,
    }
}

fn focus_of(raw: Option<String>) -> Option<EntryName> {
    match raw.map(|raw| EntryName::parse(&raw)) {
        Some(Ok(name)) => Some(name),
        Some(Err(_)) | None => None,
    }
}

fn flat(positions: &[(f32, f32)]) -> Vec<f32> {
    positions.iter().flat_map(|&(x, y)| [x, y]).collect()
}

impl BoardClient {
    fn current_brain(&self) -> Result<BrainView, BrainFailure> {
        let runtime = runtime().map_err(|_unstartable| failed(BrainProblem::RuntimeUnavailable))?;
        let loaded = runtime
            .block_on(BrainActions { api: &self.api }.load())
            .map_err(|error| load_failure(&error))?;
        Ok(loaded)
    }

    pub fn brain(&self) -> Result<BrainDto, BrainFailure> {
        let loaded = self.current_brain()?;
        let mut state = BrainState::held(&self.brain);
        let changed = state.view.as_ref() != Some(&loaded);
        let dto = brain_dto(&loaded, changed);
        state.view = Some(loaded);
        Ok(dto)
    }

    pub fn brain_list(
        &self,
        filter: BrainFilterChoice,
        query: &str,
    ) -> Result<BrainListDto, BrainFailure> {
        let held = BrainState::held(&self.brain).view.clone();
        let view = match held {
            Some(view) => view,
            None => self.current_brain()?,
        };
        let runtime = runtime().map_err(|_unstartable| failed(BrainProblem::RuntimeUnavailable))?;
        let found = runtime
            .block_on(BrainActions { api: &self.api }.search(query))
            .map_err(|error| search_failure(&error))?;
        Ok(BrainListDto {
            rows: view
                .list(filter.filter(), found.as_ref())
                .iter()
                .map(row_dto)
                .collect(),
            by_meaning: found.is_some_and(|found| found.by_meaning),
        })
    }

    pub fn brain_graph(
        &self,
        scope: GraphScope,
        by: GraphClusterBy,
        focus: Option<String>,
        hops: u32,
    ) -> GraphDto {
        let mut state = BrainState::held(&self.brain);
        let Some(view) = state.view.clone() else {
            return GraphDto {
                nodes: Vec::new(),
                edges: Vec::new(),
                groups: Vec::new(),
                width: 0.0,
                height: 0.0,
                positions: Vec::new(),
            };
        };
        let scope = match scope {
            GraphScope::Neighbourhood => BrainScope::Neighbourhood {
                focus: focus_of(focus),
                hops: usize::try_from(hops).unwrap_or(DEFAULT_HOPS),
            },
            GraphScope::Clusters => BrainScope::Clusters(match by {
                GraphClusterBy::Repo => ClusterBy::Repo,
                GraphClusterBy::Tag => ClusterBy::Tag,
            }),
            GraphScope::Everything => BrainScope::Everything,
        };
        let graph = build_graph(&view, &scope);
        let mut before = std::mem::take(&mut state.placed);
        if let Some((_, layout)) = &state.graph {
            before.extend(layout.placed());
        }
        let layout = BrainLayout::new(&graph, &before);
        let (width, height) = layout.size();
        let dto = GraphDto {
            nodes: graph
                .nodes
                .iter()
                .map(|node| GraphNodeDto {
                    name: node.name.to_string(),
                    title: title_of(&node.name),
                    kind: kind_dto(node.kind),
                    radius: node.radius(),
                    links: count(node.links),
                    group: node.group.map(count),
                })
                .collect(),
            edges: graph
                .edges
                .iter()
                .map(|edge| GraphEdgeDto {
                    from: count(edge.from),
                    to: count(edge.to),
                    shared: edge.shared,
                })
                .collect(),
            groups: graph.groups.clone(),
            width,
            height,
            positions: flat(&layout.positions()),
        };
        state.placed = before;
        state.graph = Some((graph, layout));
        dto
    }

    pub fn brain_graph_step(&self) -> GraphFrameDto {
        let mut state = BrainState::held(&self.brain);
        match &mut state.graph {
            Some((_, layout)) => {
                let settled = layout.run(TICKS_PER_CALL);
                GraphFrameDto {
                    positions: flat(&layout.positions()),
                    settled,
                }
            }
            None => GraphFrameDto {
                positions: Vec::new(),
                settled: true,
            },
        }
    }

    pub fn brain_graph_pin(&self, index: u32, x: f32, y: f32) {
        if let Some((_, layout)) = &mut BrainState::held(&self.brain).graph {
            layout.pin(usize::try_from(index).unwrap_or(usize::MAX), x, y);
        }
    }

    pub fn brain_graph_release(&self) {
        if let Some((_, layout)) = &mut BrainState::held(&self.brain).graph {
            layout.release_all();
        }
    }

    pub fn brain_graph_reheat(&self) {
        if let Some((_, layout)) = &mut BrainState::held(&self.brain).graph {
            layout.reheat();
        }
    }
}
