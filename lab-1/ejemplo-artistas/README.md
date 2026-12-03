# Ejemplo: Keycloak + API HTTP en Rust (artistas)

Demo de clase para ver, en vivo, autenticación (401) y autorización (403) con tokens JWT emitidos por Keycloak.

```
ejemplo-artistas/
├── docker-compose.yml              ← levanta las 3 piezas
├── .env.example                    ← secretos de ejemplo (cópialo a .env)
├── keycloak/
│   └── demo-artistas-realm.json    ← realm exportado, se importa solo
├── artistas-api/                   ← la API, en Rust con axum
│   ├── Dockerfile
│   ├── Cargo.toml
│   ├── openapi.yaml                ← contrato
│   └── src/
│       ├── main.rs                 ← rutas y arranque
│       ├── auth.rs                 ← middleware que valida el JWT
│       └── permisos.rs             ← matriz rol → ruta, en un solo lugar
├── cliente-reportes/               ← servicio sin usuario (Client Credentials)
│   ├── Dockerfile                  ← alpine + bash + curl + jq
│   └── reporte.sh
└── postman/
    └── demo-artistas.postman_collection.json
```

## Qué hay en Keycloak (realm `demo-artistas`)

| Elemento | Nombre | Para qué |
|---|---|---|
| Roles | `lector`, `organizador` | RBAC |
| Usuarios | `ana` / `ana123` (lector) y `oscar` / `oscar123` (lector y organizador) | Para probar el 403 |
| Cliente público | `artistas-web` | Login con PKCE desde Postman |
| Cliente confidencial | `artistas-reportes` | Client Credentials. Su cuenta de servicio tiene el rol `lector` |
| Audiencia | `artistas-api` | Se agrega al `aud` del token con el client scope `artistas-api-audience` |

El access token dura **120 segundos** a propósito, para que la renovación del cliente de reportes se vea en una clase.

## Qué hace cada pieza de código

**`main.rs`** define dos rutas con artistas guardados en memoria:

- `GET /artistas`, para cualquier rol.
- `POST /artistas`, solo para `organizador`.

**`auth.rs`** es el middleware:

1. Lee el encabezado `Authorization: Bearer ...`. Si no viene, responde 401.
2. Busca en el JWKS la llave que indica el `kid` del token. El JWKS se descarga **una sola vez al arrancar**, a propósito.
3. Valida la firma, `iss`, `aud` y `exp`. Si algo falla, responde 401 y escribe en el log el motivo exacto (`InvalidAudience`, `InvalidIssuer`, `ExpiredSignature`, `UnknownKid`...).
4. Saca los roles de `realm_access.roles` y le pregunta a `permisos.rs` si alcanzan para esa ruta. Si no, responde 403.

**`permisos.rs`** es solo una tabla: `("GET", "/artistas") → [lector, organizador]` y `("POST", "/artistas") → [organizador]`. Lo que no está en la tabla se niega.

**`reporte.sh`**:

- Pide un token con Client Credentials.
- Lo guarda junto con su hora de vencimiento.
- Cada 30 segundos llama a `GET /artistas` e imprime un resumen. Solo pide token nuevo cuando al actual le quedan menos de 30 segundos.

## Cómo darlo en clase, paso a paso

Antes: `cp .env.example .env` (opcional, los valores por defecto ya funcionan).

### 1. Levantar solo Keycloak

```bash
docker compose up keycloak
```

Abre la consola en <http://localhost:8080> (admin / admin) y muestra que el realm `demo-artistas` se importó solo, sin clics. Luego abre
<http://localhost:8080/realms/demo-artistas/.well-known/openid-configuration> y muestra los endpoints (`issuer`, `token_endpoint`, `jwks_uri`).

### 2. Pedir un token a mano

```bash
curl -s -X POST http://localhost:8080/realms/demo-artistas/protocol/openid-connect/token \
  -d grant_type=client_credentials \
  -d client_id=artistas-reportes \
  -d client_secret=artistas-reportes-secret-demo
```

Pega el `access_token` en <https://jwt.io> y señala `iss`, `aud`, `exp` y `realm_access.roles`.

### 3. Levantar la API y pegarle sin token

```bash
docker compose up artistas-api
```

La primera vez compila la imagen de Rust (varios minutos). En otra terminal:

```bash
curl -i localhost:3000/artistas
```

Devuelve **401** con `WWW-Authenticate` y `"motivo": "MissingAuthorization"`.

### 4. Login con PKCE en Postman

Importa `postman/demo-artistas.postman_collection.json`. En la colección, pestaña **Authorization**, pulsa **Get New Access Token**: se abre el login de Keycloak.

- Entra como `ana`: el GET funciona y el POST devuelve **403**.
- Entra como `oscar`: el POST devuelve **201**.

Aquí se ve en vivo la diferencia entre 401 (no sé quién eres) y 403 (sé quién eres y no puedes).

La carpeta `1 API con tokens directos` hace lo mismo sin navegador: primero corre los tres requests de `0 Keycloak` para guardar los tokens en variables y luego corre la carpeta completa con el Collection Runner.

### 5. Levantar el cliente de reportes

```bash
docker compose up cliente-reportes
```

En los logs se ve que pide el token una vez y lo reutiliza en tres llamadas, luego pide otro:

```
[reportes] pidiendo token nuevo (client_credentials) ...
[reportes] token recibido, vence en 119s. iss=... aud="artistas-api" roles=["lector"]
[reportes] GET /artistas -> 200 | 3 artistas: ... | token reutilizado 1x, le quedan 119s
[reportes] GET /artistas -> 200 | ... | token reutilizado 2x, le quedan 89s
[reportes] GET /artistas -> 200 | ... | token reutilizado 3x, le quedan 59s
[reportes] pidiendo token nuevo ...
```

### 6. Romperlo a propósito

Cada experimento es un caso del troubleshooting de la práctica. Se hace desde la consola de Keycloak, sin reiniciar nada.

| Experimento | Dónde | Qué pasa | Qué enseña |
|---|---|---|---|
| Quitar la audiencia | Clients → `artistas-reportes` → Client scopes → quitar `artistas-api-audience` | El siguiente token nuevo del cliente de reportes recibe **401** y el log de la API dice `InvalidAudience` | `aud` existe para que un token de otro sistema no sirva aquí |
| Quitar el rol `organizador` a `oscar` | Users → oscar → Role mapping | Su token viejo **sigue funcionando** hasta que vence (120 s) | Limitación del JWT sin estado: la API no consulta a Keycloak en cada petición |
| Rotar la llave del realm | Realm settings → Keys → Add providers → `rsa-generated` con prioridad mayor (p. ej. 200) | La API rechaza todo con `UnknownKid` porque solo descargó el JWKS al arrancar | Pregúntale al grupo cómo lo arreglarían. Respuesta: recargar las llaves cuando llega un `kid` desconocido. Por eso la práctica recomienda librerías que ya lo hacen |

Para volver al estado inicial: `docker compose down && docker compose up`. Keycloak **no persiste** datos a propósito.

## Un detalle que conviene explicar sí o sí

Las dos variables `KC_HOSTNAME*` del compose resuelven el error más común de la práctica:

- Postman pide el token por `localhost:8080`.
- La API descarga las llaves por `keycloak:8080`.

Sin `KC_HOSTNAME`, el `iss` del token depende del host por el que llegó la petición y no coincide con lo que espera la API, así que todo da 401 sin una razón aparente. Con `KC_HOSTNAME=http://localhost:8080` el `iss` siempre es `http://localhost:8080/realms/demo-artistas`, y con `KC_HOSTNAME_BACKCHANNEL_DYNAMIC=true` los contenedores pueden seguir hablándole por `http://keycloak:8080`.

## Probar rápido desde la terminal (sin Postman)

```bash
KC=http://localhost:8080/realms/demo-artistas/protocol/openid-connect/token

TOKEN_ANA=$(curl -s -X POST $KC -d grant_type=password -d client_id=artistas-web -d username=ana -d password=ana123 | jq -r .access_token)
TOKEN_OSCAR=$(curl -s -X POST $KC -d grant_type=password -d client_id=artistas-web -d username=oscar -d password=oscar123 | jq -r .access_token)

curl -i localhost:3000/artistas                                          # 401
curl -s localhost:3000/artistas -H "Authorization: Bearer $TOKEN_ANA"     # 200
curl -i -X POST localhost:3000/artistas -H "Authorization: Bearer $TOKEN_ANA" \
     -H 'Content-Type: application/json' -d '{"nombre":"Bohemia Suburbana","genero":"Rock"}'   # 403
curl -i -X POST localhost:3000/artistas -H "Authorization: Bearer $TOKEN_OSCAR" \
     -H 'Content-Type: application/json' -d '{"nombre":"Bohemia Suburbana","genero":"Rock"}'   # 201
```

El grant `password` está habilitado en `artistas-web` solo para estas pruebas. Un frontend real usa PKCE.

## Qué queda para el estudiante

Esto es lo que el ejemplo **no** les da:

- Pasarlo a eventos, con 3 roles y 4 endpoints.
- El servicio de Reportes en un lenguaje real distinto. En el ejemplo es un script de bash.
- Su propia colección de pruebas con los casos 401 y 403.
