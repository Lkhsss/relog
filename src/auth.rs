use std::env;

use axum::{
    Json,
    body::Body,
    extract::{Request, State},
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{COOKIE, SET_COOKIE},
    },
    middleware::Next,
    response::{IntoResponse, Response},
};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use time::OffsetDateTime;

use crate::{database::LogDatabase, error::Error, router::AppState};

const TOKEN_COOKIE: &str = "relog_token";
const TOKEN_TTL_SECONDS: i64 = 24 * 60 * 60;
/// 持久化在 `settings` 表中的 JWT 密钥。
const JWT_SECRET_KEY: &str = "relog_jwt_secret";

#[derive(Clone)]
pub struct AuthConfig {
    username: String,
    password: String,
    secret: Vec<u8>,
    /// 是否给 Cookie 加 `Secure`；`None` 表示按请求协议自动判断。
    cookie_secure: Option<bool>,
}

#[derive(Deserialize)]
pub struct LoginRequest {
    username: String,
    password: String,
}

#[derive(Serialize)]
pub struct AuthStatus {
    authenticated: bool,
}

#[derive(Serialize, Deserialize)]
struct Claims {
    sub: String,
    exp: usize,
}

impl AuthConfig {
    /// 从环境变量读取用户名密码，密钥优先取环境变量，
    /// 否则使用数据库中持久化的密钥（首次启动时随机生成）。
    pub fn from_env(db: &LogDatabase) -> Result<Self, Error> {
        let username = required_env("RELOG_USERNAME")?;
        let password = required_env("RELOG_PASSWORD")?;
        let cookie_secure = env::var("RELOG_COOKIE_SECURE")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .map(|value| parse_bool("RELOG_COOKIE_SECURE", &value))
            .transpose()?;

        let secret = match env::var("RELOG_JWT_SECRET")
            .ok()
            .filter(|secret| !secret.is_empty())
        {
            Some(secret) => secret,
            None => load_or_create_secret(db)?,
        };

        let mut auth = Self::new(&username, &password, &secret)?;
        auth.cookie_secure = cookie_secure;
        Ok(auth)
    }

    pub fn new(username: &str, password: &str, secret: &str) -> Result<Self, Error> {
        if username.is_empty() || password.is_empty() {
            return Err(Error::Configuration(
                "RELOG_USERNAME 和 RELOG_PASSWORD 不能为空".to_owned(),
            ));
        }
        if secret.len() < 32 {
            return Err(Error::Configuration(
                "RELOG_JWT_SECRET 至少需要 32 字节".to_owned(),
            ));
        }

        Ok(Self {
            username: username.to_owned(),
            password: password.to_owned(),
            secret: secret.as_bytes().to_vec(),
            cookie_secure: None,
        })
    }

    fn check_credentials(&self, username: &str, password: &str) -> bool {
        let username_matches = bool::from(username.as_bytes().ct_eq(self.username.as_bytes()));
        let password_matches = bool::from(password.as_bytes().ct_eq(self.password.as_bytes()));
        username_matches & password_matches
    }

    pub fn issue_token(&self, username: &str) -> Result<String, Error> {
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let claims = Claims {
            sub: username.to_owned(),
            exp: (now + TOKEN_TTL_SECONDS) as usize,
        };
        Ok(encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &EncodingKey::from_secret(&self.secret)?,
        )?)
    }

    fn verify_cookie(&self, cookie: &HeaderValue) -> bool {
        let Ok(cookie) = cookie.to_str() else {
            return false;
        };
        let Some(token) = cookie_token(cookie) else {
            return false;
        };
        let validation = Validation::new(Algorithm::HS256);
        let Ok(key) = DecodingKey::from_secret(&self.secret) else {
            return false;
        };
        decode::<Claims>(token, &key, &validation)
            .is_ok_and(|data| data.claims.sub == self.username)
    }

    /// 判断本次请求是否需要 `Secure` Cookie。
    ///
    /// 显式配置优先；未配置时按请求协议判断：直连 HTTP 不加 `Secure`
    /// （否则浏览器会直接丢弃 Cookie），反向代理转发 `X-Forwarded-Proto: https` 时才加。
    fn secure_cookie(&self, headers: &HeaderMap) -> bool {
        self.cookie_secure
            .unwrap_or_else(|| request_is_https(headers))
    }

    fn cookie_header(&self, token: &str, secure: bool) -> Result<HeaderValue, Error> {
        let secure_flag = if secure { "; Secure" } else { "" };
        Ok(HeaderValue::try_from(format!(
            "{TOKEN_COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/api; Max-Age={TOKEN_TTL_SECONDS}{secure_flag}"
        ))?)
    }

    fn clear_cookie_header(&self, secure: bool) -> Result<HeaderValue, Error> {
        let secure_flag = if secure { "; Secure" } else { "" };
        Ok(HeaderValue::try_from(format!(
            "{TOKEN_COOKIE}=; HttpOnly; SameSite=Strict; Path=/api; Max-Age=0; Expires=Thu, 01 Jan 1970 00:00:00 GMT{secure_flag}"
        ))?)
    }
}

/// 请求是否经由 HTTPS 到达（直连 TLS 或反向代理转发）。
fn request_is_https(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .is_some_and(|proto| proto.trim().eq_ignore_ascii_case("https"))
}

fn parse_bool(name: &str, value: &str) -> Result<bool, Error> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        other => Err(Error::Configuration(format!(
            "{name} 取值无效：{other}（可用 true/false）"
        ))),
    }
}

/// 读取数据库中的 JWT 密钥；不存在时随机生成一个 32 字节的十六进制密钥并持久化。
pub(crate) fn load_or_create_secret(db: &LogDatabase) -> Result<String, Error> {
    if let Some(secret) = db.get_setting(JWT_SECRET_KEY)? {
        return Ok(secret);
    }

    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|source| Error::Configuration(format!("生成 JWT 密钥失败: {source}")))?;
    let secret: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    // 并发启动时可能已有其他实例写入，因此插入后重新读取，保证各实例使用同一密钥。
    db.insert_setting_if_absent(JWT_SECRET_KEY, &secret)?;
    let stored = db
        .get_setting(JWT_SECRET_KEY)?
        .ok_or_else(|| Error::Configuration("无法初始化 JWT 密钥".to_owned()))?;
    if stored == secret {
        tracing::info!("已生成 JWT 密钥并写入 settings 表");
    }
    Ok(stored)
}

fn required_env(name: &str) -> Result<String, Error> {
    env::var(name).map_err(|_| Error::Configuration(format!("必须设置环境变量 {name}，且不能为空")))
}

fn cookie_token(cookie: &str) -> Option<&str> {
    let mut matching = cookie.split(';').filter_map(|part| {
        let (name, value) = part.trim().split_once('=')?;
        (name == TOKEN_COOKIE).then_some(value)
    });
    let token = matching.next()?;
    if token.is_empty() || matching.next().is_some() {
        return None;
    }
    Some(token)
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(credentials): Json<LoginRequest>,
) -> Result<Response, Error> {
    if !state
        .auth
        .check_credentials(&credentials.username, &credentials.password)
    {
        return Ok(StatusCode::UNAUTHORIZED.into_response());
    }

    let token = state.auth.issue_token(&credentials.username)?;
    let secure = state.auth.secure_cookie(&headers);
    let mut response = Json(AuthStatus {
        authenticated: true,
    })
    .into_response();
    response
        .headers_mut()
        .insert(SET_COOKIE, state.auth.cookie_header(&token, secure)?);
    Ok(response)
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, Error> {
    let secure = state.auth.secure_cookie(&headers);
    let cookie = state.auth.clear_cookie_header(secure)?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().insert(SET_COOKIE, cookie);
    Ok(response)
}

pub async fn auth_status() -> Json<AuthStatus> {
    Json(AuthStatus {
        authenticated: true,
    })
}

pub async fn require_auth(
    axum::extract::State(auth): axum::extract::State<AuthConfig>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let valid = request
        .headers()
        .get(COOKIE)
        .is_some_and(|cookie| auth.verify_cookie(cookie));
    if !valid {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue};

    use super::{AuthConfig, cookie_token, load_or_create_secret};
    use crate::database::LogDatabase;

    const SECRET: &str = "test-secret-with-at-least-32-bytes";

    #[test]
    fn token_verifies_and_rejects_tampering() {
        let auth = AuthConfig::new("user", "password", SECRET).expect("鉴权配置应有效");
        let token = auth.issue_token("user").expect("应能创建令牌");
        let cookie = format!("other=value; relog_token={token}");

        assert!(auth.verify_cookie(&cookie.parse().expect("Cookie 应合法")));
        let tampered = format!("relog_token={token}x");
        assert!(!auth.verify_cookie(&tampered.parse().expect("Cookie 应合法")));
    }

    #[test]
    fn secret_is_generated_once_and_persisted() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("系统时间应晚于 UNIX_EPOCH")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "relog-auth-secret-{}-{unique}.duckdb",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);

        let first = {
            let db = LogDatabase::open(&path).expect("应能打开测试数据库");
            let secret = load_or_create_secret(&db).expect("应能生成密钥");
            assert_eq!(secret.len(), 64);
            assert!(secret.chars().all(|c| c.is_ascii_hexdigit()));
            assert_eq!(
                load_or_create_secret(&db).expect("应能读取密钥"),
                secret,
                "同一进程内应复用已生成的密钥"
            );
            secret
        };

        let db = LogDatabase::open(&path).expect("应能重新打开测试数据库");
        assert_eq!(
            load_or_create_secret(&db).expect("应能读取密钥"),
            first,
            "重启后应读取到相同的密钥"
        );

        drop(db);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn duplicate_or_missing_cookie_token_is_rejected() {
        assert_eq!(cookie_token("other=value"), None);
        assert_eq!(cookie_token("relog_token=first; relog_token=second"), None);
    }

    #[test]
    fn secure_flag_follows_request_scheme_by_default() {
        let auth = AuthConfig::new("user", "password", SECRET).expect("鉴权配置应有效");
        let token = auth.issue_token("user").expect("应能创建令牌");

        // 直连 HTTP：Cookie 不能带 Secure，否则浏览器会丢弃
        let plain = auth
            .cookie_header(&token, auth.secure_cookie(&HeaderMap::new()))
            .expect("Cookie 应合法");
        assert!(
            !plain
                .to_str()
                .expect("Cookie 应为 ASCII")
                .contains("Secure")
        );

        // 反向代理声明 HTTPS：带上 Secure
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        let secure = auth
            .cookie_header(&token, auth.secure_cookie(&headers))
            .expect("Cookie 应合法");
        assert!(
            secure
                .to_str()
                .expect("Cookie 应为 ASCII")
                .contains("; Secure")
        );

        // 显式配置优先于请求协议
        let mut forced = AuthConfig::new("user", "password", SECRET).expect("鉴权配置应有效");
        forced.cookie_secure = Some(false);
        let cookie = forced
            .cookie_header(&token, forced.secure_cookie(&headers))
            .expect("Cookie 应合法");
        assert!(
            !cookie
                .to_str()
                .expect("Cookie 应为 ASCII")
                .contains("Secure")
        );
    }

    #[test]
    fn invalid_cookie_secure_value_is_rejected() {
        assert!(super::parse_bool("RELOG_COOKIE_SECURE", "  true ").expect("true 应合法"));
        assert!(!super::parse_bool("RELOG_COOKIE_SECURE", "off").expect("off 应合法"));
        assert!(super::parse_bool("RELOG_COOKIE_SECURE", "maybe").is_err());
    }
}
