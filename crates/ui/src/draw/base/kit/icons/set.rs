//! Значки набора ДС: перечисление `Icon` и рисунки мастеров собирает `build.rs` из
//! `assets/icons/{12,16,20}/<имя>.svg`.

use super::{
    Part::{self, Fill, Line},
    Size::{self, S12, S16, S20},
};

include!(concat!(env!("OUT_DIR"), "/icons.rs"));
