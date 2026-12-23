pub mod errors {
    pub mod v1 {
        tonic::include_proto!("plumage.errors.v1");
    }
}

pub mod board {
    pub mod v1 {
        tonic::include_proto!("plumage.board.v1");
    }
}

pub mod design {
    pub mod v1 {
        tonic::include_proto!("plumage.design.v1");
    }
}

pub mod brain {
    pub mod v1 {
        tonic::include_proto!("plumage.brain.v1");
    }
}

pub mod project {
    pub mod v1 {
        tonic::include_proto!("plumage.project.v1");
    }
}
