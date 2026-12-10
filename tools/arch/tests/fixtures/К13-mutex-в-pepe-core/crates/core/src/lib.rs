use std::sync::{Arc, Mutex};

pub struct Snapshot {
    rope: Arc<Mutex<Vec<u8>>>,
}
