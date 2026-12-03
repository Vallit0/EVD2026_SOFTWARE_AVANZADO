//! artistas-api: dos rutas con artistas guardados en memoria.
//!
//!   GET  /artistas  -> cualquier rol (lector u organizador)
//!   POST /artistas  -> solo organizador
//!   GET  /health    -> público, para saber si el proceso vive
//!
//! La autenticación (401) y la autorización (403) viven en `auth.rs`;
//! la tabla rol -> ruta vive en `permisos.rs`. Aquí solo hay rutas y datos.

mod auth;
mod permisos;

use std::{
    env,
    sync::{Arc, RwLock},
};

use axum::{
    extract::State,
    http::StatusCode,
    middleware,
    response::IntoResponse,
    routing::get,
    Extension, Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tracing::info;

use auth::{Autenticador, Claims};

#[derive(Debug, Clone, Serialize)]
struct Artista {
    id: u32,
    nombre: String,
    genero: String,
    registrado_por: String,
}

#[derive(Debug, Deserialize)]
struct NuevoArtista {
    nombre: String,
    genero: String,
}

/// "Base de datos" en memoria. Se pierde al reiniciar, a propósito.
type Db = Arc<RwLock<Vec<Artista>>>;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,artistas_api=debug".into()),
        )
        .init();

    // ---- Configuración por variables de entorno (ver docker-compose.yml) ----
    let issuer = env::var("KEYCLOAK_ISSUER")
        .unwrap_or_else(|_| "http://localhost:8080/realms/demo-artistas".into());
    let jwks_url = env::var("KEYCLOAK_JWKS_URL").unwrap_or_else(|_| {
        "http://localhost:8080/realms/demo-artistas/protocol/openid-connect/certs".into()
    });
    let audience = env::var("API_AUDIENCE").unwrap_or_else(|_| "artistas-api".into());
    let puerto: u16 = env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(3000);

    // ---- El JWKS se descarga UNA sola vez, al arrancar. A propósito. ----
    // Si Keycloak rota sus llaves, esta API rechazará todo hasta reiniciarla.
    // Ese es uno de los experimentos de la clase.
    let autenticador = Arc::new(
        Autenticador::desde_jwks_con_reintentos(&jwks_url, &issuer, &audience, 20)
            .await
            .expect("no se pudo descargar el JWKS de Keycloak"),
    );

    let db: Db = Arc::new(RwLock::new(vec![
        Artista { id: 1, nombre: "Gaby Moreno".into(), genero: "Folk / Blues".into(), registrado_por: "semilla".into() },
        Artista { id: 2, nombre: "Alux Nahual".into(), genero: "Rock".into(), registrado_por: "semilla".into() },
        Artista { id: 3, nombre: "Ricardo Arjona".into(), genero: "Pop".into(), registrado_por: "semilla".into() },
    ]));

    // Rutas protegidas: pasan por el middleware de auth ANTES de llegar al handler.
    let protegidas = Router::new()
        .route("/artistas", get(listar_artistas).post(crear_artista))
        .route_layer(middleware::from_fn_with_state(autenticador.clone(), auth::validar))
        .with_state(db);

    // Ruta pública: no requiere token.
    let publicas = Router::new().route("/health", get(|| async { Json(json!({ "status": "ok" })) }));

    let app = publicas.merge(protegidas);

    let listener = tokio::net::TcpListener::bind(("0.0.0.0", puerto))
        .await
        .expect("no se pudo abrir el puerto");
    info!(puerto, %issuer, %audience, "artistas-api escuchando");
    axum::serve(listener, app).await.expect("error del servidor");
}

/// GET /artistas — para lector y organizador.
async fn listar_artistas(State(db): State<Db>, Extension(claims): Extension<Claims>) -> impl IntoResponse {
    let artistas = db.read().expect("lock envenenado").clone();
    info!(quien = %claims.quien(), total = artistas.len(), "GET /artistas");
    Json(artistas)
}

/// POST /artistas — solo organizador (lo decide el middleware, no este handler).
async fn crear_artista(
    State(db): State<Db>,
    Extension(claims): Extension<Claims>,
    Json(nuevo): Json<NuevoArtista>,
) -> impl IntoResponse {
    if nuevo.nombre.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "el campo 'nombre' es obligatorio" })),
        )
            .into_response();
    }

    let mut artistas = db.write().expect("lock envenenado");
    let id = artistas.iter().map(|a| a.id).max().unwrap_or(0) + 1;
    let artista = Artista {
        id,
        nombre: nuevo.nombre.trim().to_string(),
        genero: nuevo.genero.trim().to_string(),
        registrado_por: claims.quien(),
    };
    artistas.push(artista.clone());
    info!(quien = %claims.quien(), id, nombre = %artista.nombre, "POST /artistas -> 201");

    (StatusCode::CREATED, Json(artista)).into_response()
}
