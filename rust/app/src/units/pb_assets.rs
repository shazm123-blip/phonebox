use axum::body::{Body, Bytes};
use axum::extract::{Extension, Path, Request};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};

use super::pb_gate::{ListenerCtx, ListenerKind};

fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(',').any(|p| p.trim().starts_with("gzip")))
        .unwrap_or(false)
}

fn serve_asset(headers: &HeaderMap, asset: &'static pb_assets::EmbeddedAsset) -> Response {
    if accepts_gzip(headers) {
        return Response::builder()
            .status(StatusCode::OK)
            .header(
                header::CONTENT_TYPE,
                HeaderValue::from_static(asset.content_type),
            )
            .header(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"))
            .header(header::VARY, HeaderValue::from_static("Accept-Encoding"))
            .body(Body::from(asset.gzipped))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    }
    match pb_assets::inflate_cached(asset) {
        Ok(raw) => Response::builder()
            .status(StatusCode::OK)
            .header(
                header::CONTENT_TYPE,
                HeaderValue::from_static(asset.content_type),
            )
            .body(Body::from(Bytes::from_owner(raw)))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

pub async fn get_root(req: Request) -> Response {
    let Some(asset) = pb_assets::lookup("settings.html") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    serve_asset(req.headers(), asset)
}

pub async fn get_cast(Extension(listener): Extension<ListenerCtx>, req: Request) -> Response {
    if listener.kind != ListenerKind::LocalHttp {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(asset) = pb_assets::lookup("cast.html") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    serve_asset(req.headers(), asset)
}

pub async fn get_favicon(req: Request) -> Response {
    let Some(asset) = pb_assets::lookup("phonebox.ico") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    serve_asset(req.headers(), asset)
}

pub async fn get_catalog(req: Request) -> Response {
    let Some(asset) = pb_assets::lookup("__catalog__.json") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    serve_asset(req.headers(), asset)
}

pub async fn get_panel_bare(req: Request) -> Response {
    let target = match req.uri().query() {
        Some(q) => format!("/panel/?{q}"),
        None => "/panel/".to_string(),
    };
    Redirect::temporary(&target).into_response()
}

pub async fn get_panel_index(req: Request) -> Response {
    match pb_assets::lookup_panel_asset("index.html") {
        Some(asset) => serve_asset(req.headers(), asset),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

pub async fn get_panel_file(Path(file): Path<String>, req: Request) -> Response {
    let name = if file.is_empty() {
        "index.html"
    } else {
        file.as_str()
    };
    match pb_assets::lookup_panel_asset(name) {
        Some(asset) => serve_asset(req.headers(), asset),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
