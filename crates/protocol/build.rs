fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=../../proto");
    tonic_prost_build::configure().compile_protos(
        &[
            "../../proto/plumage/errors/v1/errors.proto",
            "../../proto/plumage/board/v1/board.proto",
            "../../proto/plumage/design/v1/design.proto",
            "../../proto/plumage/brain/v1/brain.proto",
            "../../proto/plumage/project/v1/project.proto",
        ],
        &["../../proto"],
    )
}
