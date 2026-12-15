//! Общая обвязка `pepe`: кэш долгих ответов, предохранитель от череды паник, рабочая очередь;
//! остальное - в `pepe_lib::infra`.

pub(crate) mod answers;
pub(crate) mod guard;
pub(crate) mod work_queue;

pub(crate) use pepe_lib::infra::{clipboard, dirs, log, process, proxy, util};
