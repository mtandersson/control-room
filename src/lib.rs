//! Single-process Control Room web service.
mod demo;
pub mod http;

pub mod domain;
pub mod history;
pub mod rights;
pub mod store;

pub mod basemap;
pub mod ingest;
pub mod live;
pub mod sources;

pub mod documented_gaps;
pub mod runtime;
