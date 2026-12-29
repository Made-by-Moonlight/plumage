use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_client_app::{DesignPictures, DrawError};

pub const PNG: [u8; 12] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3, 4];

#[derive(Debug, Default)]
struct World {
    drawn: Vec<String>,
    refusal: Option<DrawError>,
    bytes: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Default)]
pub struct FakePictures(Arc<Mutex<World>>);

impl FakePictures {
    fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn refuse_with(&self, error: DrawError) {
        self.world().refusal = Some(error);
    }

    pub fn draw_bytes(&self, bytes: Vec<u8>) {
        self.world().bytes = Some(bytes);
    }

    pub fn drawn(&self) -> Vec<String> {
        self.world().drawn.clone()
    }
}

impl DesignPictures for FakePictures {
    fn draw(&self, html: &str) -> impl Future<Output = Result<Vec<u8>, DrawError>> + Send {
        let mut world = self.world();
        world.drawn.push(html.to_owned());
        std::future::ready(match &world.refusal {
            Some(error) => Err(error.clone()),
            None => Ok(world.bytes.clone().unwrap_or_else(|| PNG.to_vec())),
        })
    }
}
