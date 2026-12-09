use std::env;

use axum::{
    Json,
    body::Body,
    extract::{Request, State},
    http::{
        HeaderValue, StatusCode,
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

        if let Some(secret) = env::var("RELOG_JWT_SECRET")
            .ok()
            .filter(|secret| !secret.is_empty())
        {
            return Self::new(&username, &password, &secret);
        }

        let secret = load_or_create_secret(db)?;
        Self::new(&username, &password, &secret)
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

    fn cookie_header(&self, token: &str) -> Result<HeaderValue, Error> {
        let secure = if cfg!(debug_assertions) {
            ""
        } else {
            "; Secure"
        };
        Ok(HeaderValue::try_from(format!(
            "{TOKEN_COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/api; Max-Age={TOKEN_TTL_SECONDS}{secure}"
        ))?)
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
    Json(credentials): Json<LoginRequest>,
) -> Result<Response, Error> {
    if !state
        .auth
        .check_credentials(&credentials.username, &credentials.password)
    {
        return Ok(StatusCode::UNAUTHORIZED.into_response());
    }

    let token = state.auth.issue_token(&credentials.username)?;
    let mut response = Json(AuthStatus {
        authenticated: true,
    })
    .into_response();
    response
        .headers_mut()
        .insert(SET_COOKIE, state.auth.cookie_header(&token)?);
    Ok(response)
}

pub async fn logout() -> Result<Response, Error> {
    let secure = if cfg!(debug_assertions) {
        ""
    } else {
        "; Secure"
    };
    let cookie = HeaderValue::try_from(format!(
        "{TOKEN_COOKIE}=; HttpOnly; SameSite=Strict; Path=/api; Max-Age=0; Expires=Thu, 01 Jan 1970 00:00:00 GMT{secure}"
    ))?;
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
}
