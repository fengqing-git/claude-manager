use super::RealAccount;
use cm_proto::{ApiError, ErrorCode};

impl RealAccount {
    pub(crate) fn tcp_generation(&self) -> Option<u64> {
        self.runtime.tcp_generation()
    }

    pub(crate) async fn open_tcp_for_generation(
        &self,
        generation: u64,
        port: u16,
    ) -> Result<cm_vm::GuestStream, ApiError> {
        self.runtime
            .open_tcp_for_generation(generation, port)
            .await
            .map_err(|_| {
                ApiError::new(
                    ErrorCode::GuestUnreachable,
                    "the Linux TCP service is unavailable",
                )
            })
    }

    pub(crate) async fn open_tcp(&self, port: u16) -> Result<cm_vm::GuestStream, ApiError> {
        self.runtime.open_tcp(port).await.map_err(|_| {
            ApiError::new(
                ErrorCode::GuestUnreachable,
                "the Linux TCP service is unavailable",
            )
        })
    }
}
