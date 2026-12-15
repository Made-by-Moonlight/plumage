use plumage_backend_app::{
    ActOnClaim, AddItem, AssignItem, ClaimAction, ClaimItem, Clock, GetItem, ItemStore, ListBoard,
    NewItem,
};
use plumage_backend_domain::{Assignee, DefaultChecks, Item, Lease, Task};
use plumage_kernel::{ItemName, PlumeName, RepoName, Tag, Title};
use plumage_protocol::board::v1 as pb;
use plumage_protocol::board::v1::board_service_server::BoardService;
use tonic::{Request, Response, Status};

use crate::wire::Reader;
use crate::{status, wire};

pub struct BoardHandler<S, C> {
    store: S,
    clock: C,
    lease: Lease,
    default_checks: DefaultChecks,
}

impl<S, C> BoardHandler<S, C> {
    pub fn new(store: S, clock: C, lease: Lease, default_checks: DefaultChecks) -> Self {
        Self {
            store,
            clock,
            lease,
            default_checks,
        }
    }
}

fn holder(
    name: &str,
    plume: &str,
) -> Result<(plumage_kernel::ItemName, plumage_kernel::PlumeName), Status> {
    match (wire::name("name", name), wire::plume("plume", plume)) {
        (Ok(name), Ok(plume)) => Ok((name, plume)),
        (name, plume) => Err(status::invalid(
            &[name.err(), plume.err()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>(),
        )),
    }
}

fn new_item(request: &pb::AddItemRequest) -> Result<NewItem, Status> {
    let mut reader = Reader::default();
    let name = reader.one("name", ItemName::parse(&request.name));
    let title = reader.one("title", Title::parse(&request.title));
    let task = reader
        .optional("verifies", &request.verifies, ItemName::parse)
        .map_or(Task::Work, Task::Verify);
    let tags = reader.many("tags", &request.tags, Tag::parse);
    let brief = reader.brief(request.brief.as_ref());
    let links = reader.links(request.links.as_ref());
    match (name, title) {
        (Some(name), Some(title)) if reader.violations.is_empty() => Ok(NewItem {
            name,
            title,
            task,
            tags,
            brief,
            links,
        }),
        _ => Err(status::invalid(&reader.violations)),
    }
}

fn assignee(request: &pb::AssignItemRequest) -> Result<Assignee, Status> {
    let mut reader = Reader::default();
    let plume = reader.one("plume", PlumeName::parse(&request.plume));
    let repo = reader.one("repo", RepoName::parse(&request.repo));
    let tags = reader.many("tags", &request.tags, Tag::parse);
    match (plume, repo) {
        (Some(plume), Some(repo)) if reader.violations.is_empty() => {
            Ok(Assignee { plume, repo, tags })
        }
        _ => Err(status::invalid(&reader.violations)),
    }
}

impl<S, C> BoardHandler<S, C>
where
    S: ItemStore + 'static,
    C: Clock + 'static,
{
    async fn act(&self, name: &str, plume: &str, action: ClaimAction) -> Result<Item, Status> {
        let (name, plume) = holder(name, plume)?;
        ActOnClaim {
            store: &self.store,
            clock: &self.clock,
            lease: self.lease,
        }
        .run(&name, &plume, action)
        .await
        .map_err(|error| status::act(&error))
    }
}

#[tonic::async_trait]
impl<S, C> BoardService for BoardHandler<S, C>
where
    S: ItemStore + 'static,
    C: Clock + 'static,
{
    async fn list_items(
        &self,
        _request: Request<pb::ListItemsRequest>,
    ) -> Result<Response<pb::ListItemsResponse>, Status> {
        let board = ListBoard {
            store: &self.store,
            clock: &self.clock,
        }
        .run()
        .await
        .map_err(|error| status::list(&error))?;
        Ok(Response::new(pb::ListItemsResponse {
            now_ms: board.now.get(),
            items: board.items.iter().map(wire::item).collect(),
        }))
    }

    async fn get_item(
        &self,
        request: Request<pb::GetItemRequest>,
    ) -> Result<Response<pb::GetItemResponse>, Status> {
        let name = wire::name("name", &request.get_ref().name)
            .map_err(|violation| status::invalid(&[violation]))?;
        let view = GetItem {
            store: &self.store,
            clock: &self.clock,
        }
        .run(&name)
        .await
        .map_err(|error| status::get(&error))?;
        Ok(Response::new(wire::item_view(&view)))
    }

    async fn add_item(
        &self,
        request: Request<pb::AddItemRequest>,
    ) -> Result<Response<pb::AddItemResponse>, Status> {
        let new = new_item(request.get_ref())?;
        let item = AddItem {
            store: &self.store,
            clock: &self.clock,
            default_checks: &self.default_checks,
        }
        .run(new)
        .await
        .map_err(|error| status::add(&error))?;
        Ok(Response::new(pb::AddItemResponse {
            item: Some(wire::item(&item)),
        }))
    }

    async fn claim_item(
        &self,
        request: Request<pb::ClaimItemRequest>,
    ) -> Result<Response<pb::ClaimItemResponse>, Status> {
        let request = request.into_inner();
        let (name, plume) = holder(&request.name, &request.plume)?;
        let item = ClaimItem {
            store: &self.store,
            clock: &self.clock,
            lease: self.lease,
        }
        .run(&name, &plume)
        .await
        .map_err(|error| status::claim(&error))?;
        Ok(Response::new(pb::ClaimItemResponse {
            item: Some(wire::item(&item)),
        }))
    }

    async fn assign_item(
        &self,
        request: Request<pb::AssignItemRequest>,
    ) -> Result<Response<pb::AssignItemResponse>, Status> {
        let assignee = assignee(request.get_ref())?;
        let item = AssignItem {
            store: &self.store,
            clock: &self.clock,
            lease: self.lease,
        }
        .run(&assignee)
        .await
        .map_err(|error| status::assign_item(&error))?;
        Ok(Response::new(pb::AssignItemResponse {
            item: item.as_ref().map(wire::item),
        }))
    }

    async fn renew_claim(
        &self,
        request: Request<pb::RenewClaimRequest>,
    ) -> Result<Response<pb::RenewClaimResponse>, Status> {
        let request = request.into_inner();
        let item = self
            .act(&request.name, &request.plume, ClaimAction::Renew)
            .await?;
        Ok(Response::new(pb::RenewClaimResponse {
            item: Some(wire::item(&item)),
        }))
    }

    async fn release_claim(
        &self,
        request: Request<pb::ReleaseClaimRequest>,
    ) -> Result<Response<pb::ReleaseClaimResponse>, Status> {
        let request = request.into_inner();
        let reason = wire::release_reason("reason", request.reason)
            .map_err(|violation| status::invalid(&[violation]))?;
        let item = self
            .act(&request.name, &request.plume, ClaimAction::Release(reason))
            .await?;
        Ok(Response::new(pb::ReleaseClaimResponse {
            item: Some(wire::item(&item)),
        }))
    }

    async fn complete_item(
        &self,
        request: Request<pb::CompleteItemRequest>,
    ) -> Result<Response<pb::CompleteItemResponse>, Status> {
        let request = request.into_inner();
        let item = self
            .act(&request.name, &request.plume, ClaimAction::Complete)
            .await?;
        Ok(Response::new(pb::CompleteItemResponse {
            item: Some(wire::item(&item)),
        }))
    }
}
