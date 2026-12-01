//! Build script — kompilasi definisi protobuf ke kode Rust saat fitur `grpc`
//! aktif. Digunakan tonic-build untuk menghasilkan kode layanan gRPC (server
//! + client) dari `proto/mivon.proto`.

fn main() {
    #[cfg(feature = "grpc")]
    {
        tonic_build::compile_protos("proto/mivon.proto")
            .expect("gagal mengkompilasi protobuf");
    }
}
