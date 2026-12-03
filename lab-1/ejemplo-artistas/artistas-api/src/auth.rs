//! Middleware de autenticación (401) y autorización (403).
//!
//! Flujo por petición:
//!   1. Lee `Authorization: Bearer <token>`. Si no viene -> 401.
//!   2. Lee el `kid` del encabezado del JWT y busca esa llave en el JWKS
//!      que se descargó al arrancar. Si no está -> 401 (kid desconocido).
//!   3. Valida firma (RS256), `iss`, `aud` y `exp`. Si algo falla -> 401 y
//!      el motivo exacto queda en el log (InvalidAudience, InvalidIssuer,
//!      ExpiredSignature, InvalidSignature...).
//!   4. Saca `realm_access.roles` y le pregunta a `permisos.rs` si alcanzan
//!      para (método, ruta). Si no -> 403.
//!   5. Guarda los claims en las extensiones de la petición para el handler.

use std::{collections::HashMap, fmt, sync::Arc, time::Duration};

use axum::{
    extract::{Request, State},
    http::{header, HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use jsonwebtoken::{
    decode, decode_header,
    errors::ErrorKind,
    jwk::{Jwk, PublicKeyUse},
    Algorithm, DecodingKey, Validation,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tracing::{debug, info, warn};

use crate::permisos;

// ---------------------------------------------------------------------------
// Claims que nos interesan del access token de Keycloak
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RealmAccess {
    #[serde(default)]
    pub roles: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    /// Identificador del usuario (o de la cuenta de servicio).
    pub sub: Option<String>,
    /// Nombre de usuario legible. Lo pone el client scope `profile`.
    pub preferred_username: Option<String>,
    /// "Authorized party": el client_id que pidió el token.
    pub azp: Option<String>,
    /// Vencimiento (epoch segundos). jsonwebtoken ya lo validó.
    pub exp: u64,
    /// Roles de realm. Lo pone el client scope `roles`.
    #[serde(default)]
    pub realm_access: RealmAccess,
}

impl Claims {
    pub fn roles(&self) -> &[String] {
        &self.realm_access.roles
    }

    /// Algo legible para el log: usuario, o cliente, o sub.
    pub fn quien(&self) -> String {
        self.preferred_username
            .clone()
            .or_else(|| self.azp.clone())
            .or_else(|| self.sub.clone())
            .unwrap_or_else(|| "desconocido".into())
    }
}

// ---------------------------------------------------------------------------
// Errores de autenticación, con un código corto para el log y la respuesta
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub enum ErrorAuth {
    SinEncabezado,
    EncabezadoMalformado,
    SinKid,
    KidDesconocido(String),
    /// El token no trae `aud`. Pasa cuando al cliente le quitan el client scope
    /// de audiencia: Keycloak simplemente omite el claim.
    SinAudiencia,
    Jwt(jsonwebtoken::errors::Error),
}

impl ErrorAuth {
    /// Código corto, estable, pensado para grep en los logs.
    pub fn codigo(&self) -> String {
        match self {
            ErrorAuth::SinEncabezado => "MissingAuthorization".into(),
            ErrorAuth::EncabezadoMalformado => "MalformedAuthorization".into(),
            ErrorAuth::SinKid => "MissingKid".into(),
            ErrorAuth::KidDesconocido(_) => "UnknownKid".into(),
            ErrorAuth::SinAudiencia => "InvalidAudience".into(),
            // Debug de ErrorKind imprime exactamente InvalidAudience, InvalidIssuer,
            // ExpiredSignature, InvalidSignature, etc.
            ErrorAuth::Jwt(e) => format!("{:?}", e.kind()),
        }
    }
}

impl fmt::Display for ErrorAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorAuth::SinEncabezado => write!(f, "falta el encabezado Authorization: Bearer <token>"),
            ErrorAuth::EncabezadoMalformado => write!(f, "el encabezado Authorization no tiene la forma 'Bearer <token>'"),
            ErrorAuth::SinKid => write!(f, "el token no trae 'kid' en su encabezado"),
            ErrorAuth::KidDesconocido(kid) => write!(
                f,
                "kid '{kid}' no está en el JWKS que se descargó al arrancar (¿se rotó la llave del realm?)"
            ),
            ErrorAuth::SinAudiencia => write!(
                f,
                "el token no trae el claim 'aud' (¿le quitaron al cliente el client scope artistas-api-audience?)"
            ),
            ErrorAuth::Jwt(e) => write!(f, "token inválido: {e}"),
        }
    }
}

// ---------------------------------------------------------------------------
// Autenticador: llaves públicas + reglas de validación
// ---------------------------------------------------------------------------

pub struct Autenticador {
    /// kid -> llave pública. Se llena una vez al arrancar.
    llaves: HashMap<String, DecodingKey>,
    validacion: Validation,
}

impl Autenticador {
    /// Descarga el JWKS con reintentos (Keycloak puede tardar en arrancar).
    pub async fn desde_jwks_con_reintentos(
        jwks_url: &str,
        issuer: &str,
        audience: &str,
        intentos: u32,
    ) -> Result<Self, String> {
        let mut ultimo_error = String::new();
        for intento in 1..=intentos {
            match Self::desde_jwks(jwks_url, issuer, audience).await {
                Ok(a) => return Ok(a),
                Err(e) => {
                    ultimo_error = e;
                    warn!(intento, intentos, error = %ultimo_error, "JWKS no disponible todavía, reintentando en 3s");
                    tokio::time::sleep(Duration::from_secs(3)).await;
                }
            }
        }
        Err(ultimo_error)
    }

    /// Descarga el JWKS una vez y arma el mapa kid -> llave.
    pub async fn desde_jwks(jwks_url: &str, issuer: &str, audience: &str) -> Result<Self, String> {
        let cuerpo: serde_json::Value = reqwest::Client::new()
            .get(jwks_url)
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map_err(|e| format!("GET {jwks_url}: {e}"))?
            .error_for_status()
            .map_err(|e| format!("GET {jwks_url}: {e}"))?
            .json()
            .await
            .map_err(|e| format!("JWKS no es JSON válido: {e}"))?;

        let mut llaves = HashMap::new();
        for llave_json in cuerpo["keys"].as_array().cloned().unwrap_or_default() {
            // Keycloak publica también una llave de cifrado (use = "enc"); la ignoramos.
            let jwk: Jwk = match serde_json::from_value(llave_json.clone()) {
                Ok(j) => j,
                Err(e) => {
                    debug!(error = %e, "se omite una llave del JWKS que no se pudo interpretar");
                    continue;
                }
            };
            if matches!(jwk.common.public_key_use, Some(PublicKeyUse::Encryption)) {
                continue;
            }
            let Some(kid) = jwk.common.key_id.clone() else { continue };
            match DecodingKey::from_jwk(&jwk) {
                Ok(k) => {
                    info!(%kid, "llave pública cargada del JWKS");
                    llaves.insert(kid, k);
                }
                Err(e) => warn!(%kid, error = %e, "no se pudo construir la llave"),
            }
        }
        if llaves.is_empty() {
            return Err("el JWKS no trajo ninguna llave de firma".into());
        }

        // Reglas: RS256, iss exacto, aud debe contener la nuestra, exp obligatorio.
        let mut validacion = Validation::new(Algorithm::RS256);
        validacion.set_issuer(&[issuer]);
        validacion.set_audience(&[audience]);
        validacion.set_required_spec_claims(&["exp", "iss", "aud"]);
        validacion.leeway = 5; // segundos de tolerancia por relojes desfasados

        Ok(Self { llaves, validacion })
    }

    /// Valida firma, iss, aud y exp. Devuelve los claims o el motivo exacto.
    pub fn validar_token(&self, token: &str) -> Result<Claims, ErrorAuth> {
        let encabezado = decode_header(token).map_err(ErrorAuth::Jwt)?;
        let kid = encabezado.kid.ok_or(ErrorAuth::SinKid)?;
        let llave = self
            .llaves
            .get(&kid)
            .ok_or_else(|| ErrorAuth::KidDesconocido(kid.clone()))?;
        let datos = decode::<Claims>(token, llave, &self.validacion).map_err(|e| match e.kind() {
            ErrorKind::MissingRequiredClaim(claim) if claim == "aud" => ErrorAuth::SinAudiencia,
            _ => ErrorAuth::Jwt(e),
        })?;
        Ok(datos.claims)
    }
}

// ---------------------------------------------------------------------------
// Middleware de axum
// ---------------------------------------------------------------------------

pub async fn validar(
    State(auth): State<Arc<Autenticador>>,
    mut peticion: Request,
    siguiente: Next,
) -> Response {
    let metodo = peticion.method().as_str().to_owned();
    let ruta = peticion.uri().path().to_owned();

    // 1) Encabezado
    let token = match extraer_bearer(peticion.headers()) {
        Ok(t) => t,
        Err(e) => {
            warn!(%metodo, %ruta, motivo = %e.codigo(), "401: {e}");
            return no_autorizado(&e);
        }
    };

    // 2) y 3) Firma, iss, aud, exp
    let claims = match auth.validar_token(&token) {
        Ok(c) => c,
        Err(e) => {
            warn!(%metodo, %ruta, motivo = %e.codigo(), "401: {e}");
            return no_autorizado(&e);
        }
    };

    // 4) Roles vs. tabla de permisos
    if !permisos::autorizado(&metodo, &ruta, claims.roles()) {
        let requeridos = permisos::roles_requeridos(&metodo, &ruta).unwrap_or(&[]);
        warn!(
            %metodo, %ruta, quien = %claims.quien(),
            roles = ?claims.roles(), requeridos = ?requeridos,
            "403: rol insuficiente"
        );
        return (
            StatusCode::FORBIDDEN,
            Json(json!({
                "error": "prohibido",
                "detalle": format!("{metodo} {ruta} requiere alguno de estos roles: {requeridos:?}"),
                "tus_roles": claims.roles(),
            })),
        )
            .into_response();
    }

    debug!(%metodo, %ruta, quien = %claims.quien(), roles = ?claims.roles(), "acceso permitido");

    // 5) El handler puede leer los claims con Extension<Claims>
    peticion.extensions_mut().insert(claims);
    siguiente.run(peticion).await
}

fn extraer_bearer(headers: &HeaderMap) -> Result<String, ErrorAuth> {
    let valor = headers
        .get(header::AUTHORIZATION)
        .ok_or(ErrorAuth::SinEncabezado)?
        .to_str()
        .map_err(|_| ErrorAuth::EncabezadoMalformado)?;
    let token = valor
        .strip_prefix("Bearer ")
        .or_else(|| valor.strip_prefix("bearer "))
        .ok_or(ErrorAuth::EncabezadoMalformado)?
        .trim();
    if token.is_empty() {
        return Err(ErrorAuth::EncabezadoMalformado);
    }
    Ok(token.to_owned())
}

fn no_autorizado(e: &ErrorAuth) -> Response {
    (
        StatusCode::UNAUTHORIZED,
        // RFC 6750: la API indica cómo autenticarse.
        [(header::WWW_AUTHENTICATE, "Bearer realm=\"demo-artistas\"")],
        // En producción no se expone el motivo al cliente; aquí sí, porque es para aprender.
        Json(json!({ "error": "no autorizado", "motivo": e.codigo(), "detalle": e.to_string() })),
    )
        .into_response()
}
