use std::sync::Mutex;

static HIGHLIGHTING: Mutex<Option<u8>> = Mutex::new(None);
