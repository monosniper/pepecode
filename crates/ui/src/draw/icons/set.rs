//! Значки интерфейса: перечисление `Icon` и рисунки по размерам сетки собирает `build.rs` из
//! `assets/icons/{12,16,20}/<имя>.svg`.

use super::{
    IconPath::{self, Fill, Line},
    Size::{self, S12, S16, S20},
};

include!(concat!(env!("OUT_DIR"), "/icons.rs"));
