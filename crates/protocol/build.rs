fn main() -> std::io::Result<()> {
    tonic_prost_build::configure().compile_protos(
        &["../../proto/plumage/errors/v1/errors.proto"],
        &["../../proto"],
    )
}
