use axum::{Router, routing::get};
use memory_serve::MemoryServe;

pub fn builder() -> Router {
    let spa = spa().into_router();
    let api = api();

    Router::new().nest("/api", api).merge(spa)
}

pub fn spa() -> MemoryServe {
    memory_serve::load!()
}

pub fn api() -> Router {
    Router::new().route("/hello", get(|| async { "Hello!" }))
}
