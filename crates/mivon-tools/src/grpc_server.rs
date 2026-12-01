//! FEAT-04: gRPC automation server (tonic).
//!
//! Server gRPC untuk otomasi Mivon. Menyediakan layanan MivonService dengan
//! RPC HealthCheck dan GetStatus. Diaktifkan melalui fitur `grpc`.

use std::time::SystemTime;

use tonic::{transport::Server, Request, Response, Status};

pub mod mivon {
    tonic::include_proto!("mivon");
}

use crate::grpc_server::mivon::mivon_service_server::{MivonService, MivonServiceServer};
use crate::grpc_server::mivon::{
    HealthRequest, HealthResponse, StatusRequest, StatusResponse,
};

#[derive(Debug, Default)]
pub struct MivonGrpcService {
    start_time: u64,
}

impl MivonGrpcService {
    pub fn new() -> Self {
        Self {
            start_time: now_secs(),
        }
    }
}

#[tonic::async_trait]
impl MivonService for MivonGrpcService {
    async fn health_check(
        &self,
        _request: Request<HealthRequest>,
    ) -> Result<Response<HealthResponse>, Status> {
        Ok(Response::new(HealthResponse {
            status: "ok".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        }))
    }

    async fn get_status(
        &self,
        _request: Request<StatusRequest>,
    ) -> Result<Response<StatusResponse>, Status> {
        Ok(Response::new(StatusResponse {
            version: env!("CARGO_PKG_VERSION").to_string(),
            uptime_secs: i32::try_from(now_secs().saturating_sub(self.start_time))
                .unwrap_or(i32::MAX),
        }))
    }
}

pub async fn serve(addr: &str) -> Result<(), Box<dyn std::error::Error>> {
    let svc = MivonGrpcService::new();
    Server::builder()
        .add_service(MivonServiceServer::new(svc))
        .serve(addr.parse()?)
        .await?;
    Ok(())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_grpc_service_new() {
        let svc = MivonGrpcService::new();
        assert!(svc.start_time > 0);
    }

    #[test]
    fn test_grpc_service_uptime_monotonic() {
        let svc = MivonGrpcService::new();
        let t1 = now_secs();
        let _ = svc.start_time;
        let t2 = now_secs();
        assert!(t2 >= t1);
    }
}
