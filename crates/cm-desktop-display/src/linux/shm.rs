//! `wl_shm`: buffers in memory the client shares with this process.

use std::sync::Arc;

use wayland_server::protocol::wl_buffer::{self, WlBuffer};
use wayland_server::protocol::wl_shm::{self, WlShm};
use wayland_server::protocol::wl_shm_pool::{self, WlShmPool};
use wayland_server::{Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource};

use crate::canvas::{Alpha, check_buffer};
use crate::linux::mapping::Pool;
use crate::linux::state::State;

#[derive(Debug)]
pub(crate) struct ShmBuffer {
    pub pool: Arc<Pool>,
    pub offset: usize,
    pub width: i32,
    pub height: i32,
    pub stride: usize,
    pub alpha: Alpha,
}

impl GlobalDispatch<WlShm, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WlShm>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let shm = data_init.init(resource, ());
        shm.format(wl_shm::Format::Argb8888);
        shm.format(wl_shm::Format::Xrgb8888);
    }
}

impl Dispatch<WlShm, ()> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        shm: &WlShm,
        request: wl_shm::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let wl_shm::Request::CreatePool { id, fd, size } = request {
            let pool = usize::try_from(size)
                .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))
                .and_then(|size| Pool::new(fd, size));
            match pool {
                Ok(pool) => {
                    data_init.init(id, Arc::new(pool));
                }
                Err(_) => {
                    shm.post_error(wl_shm::Error::InvalidFd, "cannot map this pool");
                }
            }
        }
    }
}

impl Dispatch<WlShmPool, Arc<Pool>> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        resource: &WlShmPool,
        request: wl_shm_pool::Request,
        pool: &Arc<Pool>,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            wl_shm_pool::Request::CreateBuffer {
                id,
                offset,
                width,
                height,
                stride,
                format,
            } => {
                let alpha = match format.into_result() {
                    Ok(wl_shm::Format::Argb8888) => Alpha::Premultiplied,
                    Ok(wl_shm::Format::Xrgb8888) => Alpha::Opaque,
                    _ => {
                        resource.post_error(wl_shm::Error::InvalidFormat, "unsupported format");
                        return;
                    }
                };
                match check_buffer(pool.size(), offset, width, height, stride) {
                    Some((offset, stride)) => {
                        data_init.init(
                            id,
                            ShmBuffer {
                                pool: Arc::clone(pool),
                                offset,
                                width,
                                height,
                                stride,
                                alpha,
                            },
                        );
                    }
                    None => {
                        resource
                            .post_error(wl_shm::Error::InvalidStride, "buffer outside its pool");
                    }
                }
            }
            wl_shm_pool::Request::Resize { size } => {
                let resized = usize::try_from(size)
                    .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))
                    .and_then(|size| pool.resize(size));
                if resized.is_err() {
                    resource.post_error(wl_shm::Error::InvalidFd, "cannot resize this pool");
                }
            }
            wl_shm_pool::Request::Destroy => {}
            _ => {}
        }
    }
}

impl Dispatch<WlBuffer, ShmBuffer> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WlBuffer,
        _: wl_buffer::Request,
        _: &ShmBuffer,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}
