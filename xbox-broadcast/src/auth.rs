// Copyright (C) rtm516, Tim203, Pierpaolo Coletta, Marc Simon, Kas-tle (https://github.com/MCXboxBroadcast/Broadcaster)
// Copyright (C) MinecraftAuth authors (https://github.com/RaphiMC/MinecraftAuth, LGPL-3.0): RaphiMC, RK_01, 3arthqu4ke, dima_dencep, Kas-tle, Joshua Castle
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only
// Derived from MCXboxBroadcast commit b8f1c3bc7290c8c5bdf4ba6b203af40db46ffa8d. See README.md.
//! Microsoft / Xbox Live / PlayFab / Minecraft services authentication chain.
//!
//! Ported from MCXboxBroadcast `AuthManager` and MinecraftAuth `BedrockAuthManager`
//! (RaphiMC, LGPL-3.0, GPL-3.0 compatible). Copyright (C) 2022-2026 RK_01/RaphiMC and contributors.
//! Part of perforizon-xbox-broadcast, GPL-3.0-only.
//!
//! Chain: MSA device code -> device token -> SISU (user + title token) -> XSTS (xboxlive.com and
//! the PlayFab relying party) -> PlayFab LoginWithXbox -> Minecraft services session (MCToken).
//! Only the refresh token and device key are persisted; all other tokens are re-derived and
//! refreshed lazily when they are within `SKEW` seconds of expiry. Nothing here logs a token.

use crate::http::{Http, Request, Response};
use crate::sign::{proof_key, sign_request};
use crate::store::{Persist, SecretStore};
use crate::util::Clock;
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use p256::ecdsa::SigningKey;
use serde::Deserialize;
use serde_json::{json, Value};
use std::fmt;
use std::sync::Arc;
use time::format_description::well_known::{Rfc2822, Rfc3339};
use time::OffsetDateTime;

pub const CLIENT_ID: &str = "0000000048183522"; // Minecraft Android title
pub const SCOPE: &str = "service::user.auth.xboxlive.com::MBI_SSL";
pub const DEVICE_TYPE: &str = "Android";
pub const PLAYFAB_TITLE: &str = "20CA2";
const MSA_BASE: &str = "https://login.live.com/";
const BEDROCK_RP: &str = "https://multiplayer.minecraft.net/";
const XBL_RP: &str = "http://xboxlive.com";
const PLAYFAB_RP: &str = "https://b980a380.minecraft.playfabapi.com/";
/// Tokens are renewed this many seconds before their stated expiry.
pub const SKEW: i64 = 300;

#[derive(Debug, Clone, PartialEq)]
pub enum AuthError {
    /// No usable refresh token: the owner has to do the device-code sign-in.
    SignInRequired,
    AgeVerification,
    Xbl {
        xerr: u64,
        msg: String,
    },
    Denied(String),
    Expired,
    Http(String),
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AuthError::SignInRequired => write!(f, "sign-in required"),
            AuthError::AgeVerification => {
                write!(f, "the account needs age verification on xbox.com")
            }
            AuthError::Xbl { xerr, msg } => write!(f, "xbox error {xerr}: {msg}"),
            AuthError::Denied(s) => write!(f, "sign-in denied: {s}"),
            AuthError::Expired => write!(f, "device code expired"),
            AuthError::Http(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for AuthError {}
pub type Result<T> = std::result::Result<T, AuthError>;

pub fn valid(exp: Option<i64>, now: i64) -> bool {
    exp.is_some_and(|e| e - SKEW > now)
}

#[derive(Clone)]
struct Tok {
    value: String,
    exp: i64,
}

#[derive(Clone)]
struct Xsts {
    token: String,
    uhs: String,
    exp: i64,
}

impl Xsts {
    fn header(&self) -> String {
        format!("XBL3.0 x={};{}", self.uhs, self.token)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub xuid: String,
    pub gamertag: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

pub struct AuthManager {
    http: Arc<dyn Http>,
    clock: Arc<dyn Clock>,
    store: Arc<dyn SecretStore>,
    persist: Persist,
    key: SigningKey,
    game_version: String,
    fallback_versions: Vec<String>,
    offset: Option<i64>,
    msa: Option<Tok>,
    device: Option<Tok>,
    user: Option<Tok>,
    title: Option<Tok>,
    xsts: Option<Xsts>,
    xsts_pf: Option<Xsts>,
    playfab: Option<Tok>,
    mc: Option<Tok>,
    profile: Option<Profile>,
}

fn rfc3339(s: &str) -> Option<i64> {
    OffsetDateTime::parse(s, &Rfc3339)
        .ok()
        .map(|d| d.unix_timestamp())
}

const SESSION_START_ATTEMPTS: u32 = 2;

const SESSION_START_RETRY_MS: u64 = if cfg!(test) { 0 } else { 2000 };

fn error_snippet(body: &str) -> String {
    let flat: String = body
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let cleaned = flat
        .split_whitespace()
        .map(|w| if w.contains("eyJ") { "<redacted>" } else { w })
        .collect::<Vec<_>>()
        .join(" ");
    cleaned.chars().take(240).collect()
}

fn http_err(e: String) -> AuthError {
    AuthError::Http(e)
}

impl AuthManager {
    pub fn new(
        http: Arc<dyn Http>,
        clock: Arc<dyn Clock>,
        store: Arc<dyn SecretStore>,
        game_version: &str,
    ) -> Result<Self> {
        let persist = match store.load().map_err(AuthError::Http)? {
            Some(p) => p,
            None => {
                let key = SigningKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
                let p = Persist {
                    device_id: uuid::Uuid::new_v4().to_string(),
                    device_key: STANDARD.encode(key.to_bytes()),
                    msa_refresh: None,
                };
                store.save(&p).map_err(AuthError::Http)?;
                p
            }
        };
        let raw = STANDARD
            .decode(&persist.device_key)
            .map_err(|e| AuthError::Http(format!("device key: {e}")))?;
        let key = SigningKey::from_slice(&raw)
            .map_err(|e| AuthError::Http(format!("device key: {e}")))?;
        Ok(AuthManager {
            http,
            clock,
            store,
            persist,
            key,
            game_version: game_version.to_string(),
            fallback_versions: Vec::new(),
            offset: None,
            msa: None,
            device: None,
            user: None,
            title: None,
            xsts: None,
            xsts_pf: None,
            playfab: None,
            mc: None,
            profile: None,
        })
    }

    /// The Bedrock game version sent to Minecraft services; must be set before the first `mc_header`.
    pub fn set_game_version(&mut self, v: &str) {
        if self.game_version != v {
            self.game_version = v.to_string();
            self.mc = None; // the cached token was issued for another version
        }
    }

    fn start_session(
        &mut self,
        version: &str,
        ticket: &str,
    ) -> std::result::Result<Response, String> {
        let body = json!({
            "device": {
                "applicationType": "MinecraftPE",
                "gameVersion": version,
                "id": self.persist.device_id.replace('-', ""),
                "memory": 32u64 * 1024 * 1024 * 1024,
                "hardwareMemoryTier": 5,
                "platform": "Windows10",
                "playFabTitleId": PLAYFAB_TITLE,
                "storePlatform": "uwp.store",
                "type": "Windows10",
            },
            "user": {
                "language": "en", "regionCode": "US", "languageCode": "en-US",
                "tokenType": "PlayFab", "token": ticket,
            },
        });
        let mut attempt = 0;
        loop {
            attempt += 1;
            let r = self
                .http
                .send(
                    Request::post(
                        "https://authorization.franchise.minecraft-services.net/api/v1.0/session/start",
                    )
                    .json(&body),
                )
                .map_err(|e| e.to_string())?;
            if r.ok() {
                return Ok(r);
            }
            if r.status >= 500 && attempt < SESSION_START_ATTEMPTS {
                std::thread::sleep(std::time::Duration::from_millis(SESSION_START_RETRY_MS));
                continue;
            }
            return Err(format!(
                "minecraft session start failed ({}, game version {}): {}",
                r.status,
                version,
                error_snippet(&r.text())
            ));
        }
    }

    pub fn probe_session(&mut self) -> Result<Vec<String>> {
        let ticket = self.ensure_playfab()?;
        let dashed = self.persist.device_id.clone();
        let undashed = dashed.replace('-', "");
        let gib = 1024u64 * 1024 * 1024;
        let mk = |ver: &str,
                  id: &str,
                  mem: Option<u64>,
                  plat: &str,
                  store: &str,
                  ty: &str,
                  lang: (&str, &str, &str)| {
            let mut dev = json!({
                "applicationType": "MinecraftPE",
                "gameVersion": ver,
                "id": id,
                "platform": plat,
                "playFabTitleId": PLAYFAB_TITLE,
                "storePlatform": store,
                "type": ty,
            });
            if let Some(m) = mem {
                dev["memory"] = json!(m * gib);
                dev["hardwareMemoryTier"] = json!(5);
            }
            json!({
                "device": dev,
                "user": {"language": lang.0, "regionCode": lang.1, "languageCode": lang.2,
                         "tokenType": "PlayFab", "token": ticket},
            })
        };
        let en = ("en", "US", "en-US");
        let variants: Vec<(&str, Value)> = vec![
            (
                "base 26.66",
                mk(
                    "26.66",
                    &undashed,
                    Some(32),
                    "Windows10",
                    "uwp.store",
                    "Windows10",
                    en,
                ),
            ),
            (
                "base 26.60",
                mk(
                    "26.60",
                    &undashed,
                    Some(32),
                    "Windows10",
                    "uwp.store",
                    "Windows10",
                    en,
                ),
            ),
            (
                "dashed id",
                mk(
                    "26.66",
                    &dashed,
                    Some(32),
                    "Windows10",
                    "uwp.store",
                    "Windows10",
                    en,
                ),
            ),
            (
                "no memory",
                mk(
                    "26.66",
                    &undashed,
                    None,
                    "Windows10",
                    "uwp.store",
                    "Windows10",
                    en,
                ),
            ),
            (
                "version 1.21.100",
                mk(
                    "1.21.100",
                    &undashed,
                    Some(32),
                    "Windows10",
                    "uwp.store",
                    "Windows10",
                    en,
                ),
            ),
            (
                "version 1.21.0.0",
                mk(
                    "1.21.0.0",
                    &undashed,
                    Some(32),
                    "Windows10",
                    "uwp.store",
                    "Windows10",
                    en,
                ),
            ),
            (
                "android",
                mk(
                    "26.66",
                    &undashed,
                    Some(8),
                    "Android",
                    "googleplay",
                    "Android",
                    en,
                ),
            ),
            (
                "fr locale",
                mk(
                    "26.66",
                    &undashed,
                    Some(32),
                    "Windows10",
                    "uwp.store",
                    "Windows10",
                    ("fr", "FR", "fr-FR"),
                ),
            ),
        ];
        let mut out = Vec::new();
        for (label, body) in variants {
            let line = match self.http.send(
                Request::post(
                    "https://authorization.franchise.minecraft-services.net/api/v1.0/session/start",
                )
                .json(&body),
            ) {
                Ok(r) if r.ok() => format!("{label}: {} ok", r.status),
                Ok(r) => format!("{label}: {} {}", r.status, error_snippet(&r.text())),
                Err(e) => format!("{label}: transport {e}"),
            };
            out.push(line);
        }
        Ok(out)
    }

    pub fn set_fallback_versions(&mut self, v: Vec<String>) {
        self.fallback_versions = v;
    }

    pub fn has_login(&self) -> bool {
        self.persist.msa_refresh.is_some()
    }

    fn now(&self) -> i64 {
        self.clock.now()
    }

    fn save(&self) -> Result<()> {
        self.store.save(&self.persist).map_err(AuthError::Http)
    }

    // ---- MSA ----

    pub fn device_code_start(&mut self) -> Result<DeviceCode> {
        let r = self
            .http
            .send(
                Request::post(format!("{MSA_BASE}oauth20_connect.srf")).form(&[
                    ("client_id", CLIENT_ID),
                    ("scope", SCOPE),
                    ("response_type", "device_code"),
                ]),
            )
            .map_err(http_err)?;
        if !r.ok() {
            return Err(AuthError::Http(format!(
                "device code request failed ({})",
                r.status
            )));
        }
        r.json::<DeviceCode>().map_err(http_err)
    }

    fn set_msa(&mut self, v: &Value) -> Result<()> {
        let access = v["access_token"]
            .as_str()
            .ok_or_else(|| AuthError::Http("no access_token".into()))?;
        let exp = self.now() + v["expires_in"].as_i64().unwrap_or(3600);
        self.msa = Some(Tok {
            value: access.to_string(),
            exp,
        });
        if let Some(rt) = v["refresh_token"].as_str() {
            self.persist.msa_refresh = Some(rt.to_string());
            self.save()?;
        }
        Ok(())
    }

    /// Blocks until the owner finished the device-code sign-in (or it failed or expired).
    pub fn device_code_poll(&mut self, dc: &DeviceCode) -> Result<()> {
        let deadline = self.now() + dc.expires_in as i64;
        let mut interval = dc.interval.max(1);
        loop {
            if self.now() >= deadline {
                return Err(AuthError::Expired);
            }
            if !self.clock.sleep(interval) {
                return Err(AuthError::Denied("interrupted".into()));
            }
            let r = self
                .http
                .send(
                    Request::post(format!("{MSA_BASE}oauth20_token.srf")).form(&[
                        ("client_id", CLIENT_ID),
                        ("grant_type", "device_code"),
                        ("device_code", &dc.device_code),
                    ]),
                )
                .map_err(http_err)?;
            let v: Value = r.json().unwrap_or(Value::Null);
            if r.ok() {
                return self.set_msa(&v);
            }
            match v["error"].as_str().unwrap_or("") {
                "authorization_pending" => {}
                "slow_down" => interval += 5,
                "authorization_declined" | "access_denied" => {
                    return Err(AuthError::Denied("declined".into()))
                }
                "expired_token" => return Err(AuthError::Expired),
                _ => return Err(AuthError::Http(format!("token poll failed ({})", r.status))),
            }
        }
    }

    fn ensure_msa(&mut self) -> Result<String> {
        if valid(self.msa.as_ref().map(|t| t.exp), self.now()) {
            return Ok(self.msa.as_ref().unwrap().value.clone());
        }
        let rt = self
            .persist
            .msa_refresh
            .clone()
            .ok_or(AuthError::SignInRequired)?;
        let r = self
            .http
            .send(
                Request::post(format!("{MSA_BASE}oauth20_token.srf")).form(&[
                    ("client_id", CLIENT_ID),
                    ("scope", SCOPE),
                    ("grant_type", "refresh_token"),
                    ("refresh_token", &rt),
                ]),
            )
            .map_err(http_err)?;
        let v: Value = r.json().unwrap_or(Value::Null);
        if r.ok() {
            self.set_msa(&v)?;
            return Ok(self.msa.as_ref().unwrap().value.clone());
        }
        if v["error"] == "invalid_grant" {
            self.persist.msa_refresh = None;
            self.save()?;
            return Err(AuthError::SignInRequired);
        }
        Err(AuthError::Http(format!(
            "msa refresh failed ({})",
            r.status
        )))
    }

    // ---- Xbox Live ----

    /// Seconds to add to the local clock so signed requests match Microsoft's clock.
    fn clock_offset(&mut self) -> i64 {
        if let Some(o) = self.offset {
            return o;
        }
        let o = self
            .http
            .send(Request::get(MSA_BASE))
            .ok()
            .and_then(|r| {
                r.header("Date")
                    .and_then(|d| OffsetDateTime::parse(d, &Rfc2822).ok())
            })
            .map(|d| d.unix_timestamp() - self.now())
            .unwrap_or(0);
        self.offset = Some(o);
        o
    }

    fn xbl_post(
        &mut self,
        url: &str,
        body: Value,
        contract: Option<&str>,
        signed: bool,
    ) -> Result<Value> {
        let mut req = Request::post(url).json(&body);
        if let Some(c) = contract {
            req = req.header("x-xbl-contract-version", c);
        }
        if signed {
            let t = self.now() + self.clock_offset();
            req = sign_request(req, &self.key, t);
        }
        let r = self.http.send(req).map_err(http_err)?;
        if r.ok() {
            return r.json().map_err(http_err);
        }
        Err(xbl_error(url, &r))
    }

    fn ensure_device(&mut self) -> Result<String> {
        if valid(self.device.as_ref().map(|t| t.exp), self.now()) {
            return Ok(self.device.as_ref().unwrap().value.clone());
        }
        let body = json!({
            "Properties": {
                "DeviceType": DEVICE_TYPE,
                "Id": format!("{{{}}}", self.persist.device_id),
                "AuthMethod": "ProofOfPossession",
                "ProofKey": proof_key(&self.key),
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT",
        });
        let v = self.xbl_post(
            "https://device.auth.xboxlive.com/device/authenticate",
            body,
            Some("1"),
            true,
        )?;
        let t = tok_from(&v)?;
        self.device = Some(t.clone());
        Ok(t.value)
    }

    fn ensure_sisu(&mut self) -> Result<()> {
        let now = self.now();
        if valid(self.user.as_ref().map(|t| t.exp), now)
            && valid(self.title.as_ref().map(|t| t.exp), now)
        {
            return Ok(());
        }
        let msa = self.ensure_msa()?;
        let device = self.ensure_device()?;
        let body = json!({
            "Sandbox": "RETAIL",
            "UseModernGamertag": true,
            "AppId": CLIENT_ID,
            "AccessToken": format!("t={msa}"),
            "DeviceToken": device,
            "ProofKey": proof_key(&self.key),
            "RelyingParty": BEDROCK_RP,
        });
        let v = self.xbl_post("https://sisu.xboxlive.com/authorize", body, None, true)?;
        self.user = Some(tok_from(&v["UserToken"])?);
        self.title = Some(tok_from(&v["TitleToken"])?);
        Ok(())
    }

    fn fetch_xsts(&mut self, rp: &str) -> Result<Xsts> {
        self.ensure_sisu()?;
        let device = self.ensure_device()?;
        let body = json!({
            "Properties": {
                "SandboxId": "RETAIL",
                "DeviceToken": device,
                "UserTokens": [self.user.as_ref().unwrap().value],
                "TitleToken": self.title.as_ref().unwrap().value,
            },
            "RelyingParty": rp,
            "TokenType": "JWT",
        });
        let v = self.xbl_post(
            "https://xsts.auth.xboxlive.com/xsts/authorize",
            body,
            Some("1"),
            false,
        )?;
        Ok(Xsts {
            token: v["Token"]
                .as_str()
                .ok_or_else(|| AuthError::Http("xsts: no token".into()))?
                .to_string(),
            uhs: v["DisplayClaims"]["xui"][0]["uhs"]
                .as_str()
                .ok_or_else(|| AuthError::Http("xsts: no uhs".into()))?
                .to_string(),
            exp: rfc3339(v["NotAfter"].as_str().unwrap_or("")).unwrap_or(self.now() + 3600),
        })
    }

    /// `Authorization` header value for Xbox Live APIs, refreshed when due.
    pub fn xbl_header(&mut self) -> Result<String> {
        if !valid(self.xsts.as_ref().map(|x| x.exp), self.now()) {
            self.xsts = Some(self.fetch_xsts(XBL_RP)?);
        }
        Ok(self.xsts.as_ref().unwrap().header())
    }

    /// Sends a request with the Xbox Authorization header; one retry with a fresh token on 401.
    pub fn call(&mut self, req: Request) -> Result<Response> {
        for attempt in 0..2 {
            let h = self.xbl_header()?;
            let r = self
                .http
                .send(req.clone().header("Authorization", h))
                .map_err(http_err)?;
            if r.status == 401 && attempt == 0 {
                self.xsts = None;
                continue;
            }
            return Ok(r);
        }
        unreachable!()
    }

    pub fn profile(&mut self) -> Result<Profile> {
        if let Some(p) = &self.profile {
            return Ok(p.clone());
        }
        let r = self.call(
            Request::get(
                "https://profile.xboxlive.com/users/me/profile/settings?settings=Gamertag",
            )
            .header("x-xbl-contract-version", "3"),
        )?;
        if !r.ok() {
            return Err(AuthError::Http(format!(
                "profile request failed ({})",
                r.status
            )));
        }
        let v: Value = r.json().map_err(http_err)?;
        let u = &v["profileUsers"][0];
        let gamertag = u["settings"]
            .as_array()
            .and_then(|a| a.iter().find(|s| s["id"] == "Gamertag"))
            .and_then(|s| s["value"].as_str())
            .unwrap_or("")
            .to_string();
        let p = Profile {
            xuid: u["id"]
                .as_str()
                .ok_or_else(|| AuthError::Http("profile: no id".into()))?
                .to_string(),
            gamertag,
        };
        self.profile = Some(p.clone());
        Ok(p)
    }

    // ---- PlayFab / Minecraft services ----

    fn ensure_playfab(&mut self) -> Result<String> {
        if valid(self.playfab.as_ref().map(|t| t.exp), self.now()) {
            return Ok(self.playfab.as_ref().unwrap().value.clone());
        }
        if !valid(self.xsts_pf.as_ref().map(|x| x.exp), self.now()) {
            self.xsts_pf = Some(self.fetch_xsts(PLAYFAB_RP)?);
        }
        let body = json!({
            "CreateAccount": true,
            "InfoRequestParameters": {"GetPlayerProfile": true, "GetUserAccountInfo": true},
            "TitleId": PLAYFAB_TITLE,
            "XboxToken": self.xsts_pf.as_ref().unwrap().header(),
        });
        let url = format!(
            "https://{}.playfabapi.com/Client/LoginWithXbox",
            PLAYFAB_TITLE.to_lowercase()
        );
        let r = self
            .http
            .send(Request::post(&url).json(&body))
            .map_err(http_err)?;
        if !r.ok() {
            return Err(AuthError::Http(format!(
                "playfab login failed ({})",
                r.status
            )));
        }
        let v: Value = r.json().map_err(http_err)?;
        let d = &v["data"];
        let ticket = d["SessionTicket"]
            .as_str()
            .ok_or_else(|| AuthError::Http("playfab: no SessionTicket".into()))?
            .to_string();
        let exp = d["EntityToken"]["TokenExpiration"]
            .as_str()
            .and_then(rfc3339)
            .unwrap_or(self.now() + 6 * 3600);
        self.playfab = Some(Tok {
            value: ticket.clone(),
            exp,
        });
        Ok(ticket)
    }

    /// The `MCToken ...` Authorization value for Minecraft services (signaling, gallery).
    pub fn mc_header(&mut self) -> Result<String> {
        if valid(self.mc.as_ref().map(|t| t.exp), self.now()) {
            return Ok(self.mc.as_ref().unwrap().value.clone());
        }
        let ticket = self.ensure_playfab()?;
        let mut candidates = vec![self.game_version.clone()];
        for v in &self.fallback_versions {
            if !candidates.contains(v) {
                candidates.push(v.clone());
            }
        }
        let mut last = String::new();
        let mut found = None;
        for version in candidates {
            match self.start_session(&version, &ticket) {
                Ok(r) => {
                    self.game_version = version;
                    found = Some(r);
                    break;
                }
                Err(e) => last = e,
            }
        }
        let r = match found {
            Some(r) => r,
            None => return Err(AuthError::Http(last)),
        };
        let v: Value = r.json().map_err(http_err)?;
        let res = &v["result"];
        let header = res["authorizationHeader"]
            .as_str()
            .ok_or_else(|| AuthError::Http("session/start: no header".into()))?
            .to_string();
        let exp = res["validUntil"]
            .as_str()
            .and_then(rfc3339)
            .unwrap_or(self.now() + 3600);
        self.mc = Some(Tok {
            value: header.clone(),
            exp,
        });
        Ok(header)
    }

    /// The `pmid` claim of the MCToken, published as `PmsgId` in the session.
    pub fn pmid(&mut self) -> Result<String> {
        let h = self.mc_header()?;
        jwt_claim(&h, "pmid").ok_or_else(|| AuthError::Http("MCToken has no pmid claim".into()))
    }

    /// Forces a full re-derivation of the cached tokens (after a 401 on Minecraft services, say).
    pub fn forget_tokens(&mut self) {
        self.xsts = None;
        self.xsts_pf = None;
        self.playfab = None;
        self.mc = None;
    }

    pub fn clear_login(&mut self) -> Result<()> {
        self.persist.msa_refresh = None;
        self.msa = None;
        self.save()
    }
}

fn tok_from(v: &Value) -> Result<Tok> {
    let value = v["Token"]
        .as_str()
        .ok_or_else(|| AuthError::Http("response without Token".into()))?;
    let exp = rfc3339(v["NotAfter"].as_str().unwrap_or("")).unwrap_or(0);
    Ok(Tok {
        value: value.to_string(),
        exp,
    })
}

fn xbl_error(url: &str, r: &Response) -> AuthError {
    let host = url.split('/').nth(2).unwrap_or("xbox");
    if let Ok(v) = r.json::<Value>() {
        if let Some(x) = v["XErr"].as_u64() {
            return match x {
                2148916236 | 2148916237 => AuthError::AgeVerification,
                2148916233 => AuthError::Xbl {
                    xerr: x,
                    msg: "the account has no Xbox profile, create one at xbox.com".into(),
                },
                2148916235 => AuthError::Xbl {
                    xerr: x,
                    msg: "Xbox Live is not available in this country".into(),
                },
                2148916238 => AuthError::Xbl {
                    xerr: x,
                    msg: "child account must be added to a family".into(),
                },
                _ => AuthError::Xbl {
                    xerr: x,
                    msg: "xsts refused".into(),
                },
            };
        }
    }
    AuthError::Http(format!("{host} returned {}", r.status))
}

pub fn jwt_claim(jwt_or_header: &str, claim: &str) -> Option<String> {
    let jwt = jwt_or_header.rsplit(' ').next()?;
    let payload = jwt.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    v[claim].as_str().map(str::to_string)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::http::fake::FakeHttp;
    use crate::store::MemStore;
    use crate::util::FakeClock;

    pub fn jwt(claims: Value) -> String {
        format!("h.{}.s", URL_SAFE_NO_PAD.encode(claims.to_string()))
    }

    const NOW: i64 = 1_800_000_000; // far enough from 1970 for RFC3339 maths, fixed for determinism

    fn iso(secs: i64) -> String {
        OffsetDateTime::from_unix_timestamp(secs)
            .unwrap()
            .format(&Rfc3339)
            .unwrap()
    }

    /// Scripted Microsoft/Xbox/PlayFab/Minecraft endpoints.
    pub fn scripted() -> Arc<FakeHttp> {
        FakeHttp::new(|r| {
            let u = r.url.as_str();
            let xsts = |tok: &str| {
                Response::new(200, &json!({"Token": tok, "NotAfter": iso(NOW + 16 * 3600), "DisplayClaims": {"xui": [{"uhs": "UHS"}]}}).to_string())
            };
            if u.starts_with("https://login.live.com/oauth20_token") {
                Response::new(
                    200,
                    r#"{"access_token":"MSA-ACCESS","refresh_token":"MSA-REFRESH2","expires_in":3600}"#,
                )
            } else if u == "https://login.live.com/" {
                Response::new(200, "").with_header("Date", "Sun, 17 Jan 2027 08:00:00 GMT")
            } else if u.contains("device/authenticate") {
                Response::new(
                    200,
                    &json!({"Token": "DEVTOK", "NotAfter": iso(NOW + 14 * 86400)}).to_string(),
                )
            } else if u.contains("sisu.xboxlive.com") {
                Response::new(
                    200,
                    &json!({"UserToken": {"Token": "USERTOK", "NotAfter": iso(NOW + 86400)}, "TitleToken": {"Token": "TITLETOK", "NotAfter": iso(NOW + 86400)}}).to_string(),
                )
            } else if u.contains("xsts/authorize") {
                let body: Value = serde_json::from_slice(&r.body).unwrap();
                if body["RelyingParty"] == "http://xboxlive.com" {
                    xsts("XSTS-XBL")
                } else {
                    xsts("XSTS-PF")
                }
            } else if u.contains("playfabapi.com/Client/LoginWithXbox") {
                Response::new(200, &json!({"data": {"SessionTicket": "PFTICKET", "EntityToken": {"TokenExpiration": iso(NOW + 86400)}}}).to_string())
            } else if u.contains("session/start") {
                Response::new(
                    200,
                    &json!({"result": {"authorizationHeader": format!("MCToken {}", jwt(json!({"pmid": "PMID-1"}))), "validUntil": iso(NOW + 86400)}}).to_string(),
                )
            } else if u.contains("profile.xboxlive.com") {
                Response::new(
                    200,
                    r#"{"profileUsers":[{"id":"2535400000000001","settings":[{"id":"Gamertag","value":"TestTag"}]}]}"#,
                )
            } else {
                Response::new(404, "")
            }
        })
    }

    pub fn manager(
        http: Arc<FakeHttp>,
        clock: Arc<FakeClock>,
        persist: Option<Persist>,
    ) -> (AuthManager, Arc<MemStore>) {
        let store = Arc::new(MemStore::default());
        *store.0.lock().unwrap() = persist;
        (
            AuthManager::new(http, clock, store.clone(), "26.20").unwrap(),
            store,
        )
    }

    pub fn logged_in_persist() -> Persist {
        let key = SigningKey::from_slice(&[9u8; 32]).unwrap();
        Persist {
            device_id: "11111111-2222-3333-4444-555555555555".into(),
            device_key: STANDARD.encode(key.to_bytes()),
            msa_refresh: Some("MSA-REFRESH".into()),
        }
    }

    #[test]
    fn full_chain_from_refresh_token() {
        let http = scripted();
        let (mut a, store) = manager(http.clone(), FakeClock::new(NOW), Some(logged_in_persist()));
        let p = a.profile().unwrap();
        assert_eq!(
            p,
            Profile {
                xuid: "2535400000000001".into(),
                gamertag: "TestTag".into()
            }
        );
        assert_eq!(a.xbl_header().unwrap(), "XBL3.0 x=UHS;XSTS-XBL");
        assert_eq!(a.pmid().unwrap(), "PMID-1");
        // the rotated refresh token is persisted, nothing else secret besides the device key
        assert_eq!(
            store
                .0
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .msa_refresh
                .as_deref(),
            Some("MSA-REFRESH2")
        );
        let urls: Vec<String> = http.requests().iter().map(|r| r.url.clone()).collect();
        assert!(urls.iter().any(|u| u.contains("sisu.xboxlive.com")));
        // device + sisu requests are signed, xsts requests are not
        for r in http.requests() {
            let signed = r.get_header("Signature").is_some();
            assert_eq!(
                signed,
                r.url.contains("device/authenticate") || r.url.contains("sisu.xboxlive.com"),
                "{}",
                r.url
            );
        }
        // session/start carries the configured game version and the undashed device id
        let s = http
            .requests()
            .into_iter()
            .find(|r| r.url.contains("session/start"))
            .unwrap();
        let b: Value = serde_json::from_slice(&s.body).unwrap();
        assert_eq!(b["device"]["gameVersion"], "26.20");
        assert_eq!(b["device"]["id"], "11111111222233334444555555555555");
        assert_eq!(b["user"]["token"], "PFTICKET");
    }

    #[test]
    fn signature_uses_microsoft_clock_offset() {
        let http = scripted();
        let clock = FakeClock::new(NOW);
        let (mut a, _) = manager(http.clone(), clock, Some(logged_in_persist()));
        a.ensure_device().unwrap();
        let sig = http
            .requests()
            .into_iter()
            .find(|r| r.get_header("Signature").is_some())
            .unwrap();
        let raw = STANDARD
            .decode(sig.get_header("Signature").unwrap())
            .unwrap();
        let ts = u64::from_be_bytes(raw[4..12].try_into().unwrap());
        // the fake clock never advances, so the signed time equals the server Date header
        let expect = OffsetDateTime::parse("Sun, 17 Jan 2027 08:00:00 GMT", &Rfc2822)
            .unwrap()
            .unix_timestamp();
        assert_eq!(ts, crate::sign::windows_timestamp(expect));
    }

    #[test]
    fn cached_tokens_are_reused_until_inside_the_skew_window() {
        let http = scripted();
        let clock = FakeClock::new(NOW);
        let (mut a, _) = manager(http.clone(), clock.clone(), Some(logged_in_persist()));
        a.xbl_header().unwrap();
        let n = http.requests().len();
        a.xbl_header().unwrap();
        assert_eq!(
            http.requests().len(),
            n,
            "valid token must not trigger requests"
        );
        // XSTS lives 16h; move to 1 second before the skew boundary: still cached
        clock.advance(16 * 3600 - SKEW - 1);
        a.xbl_header().unwrap();
        assert_eq!(http.requests().len(), n);
        // inside the skew window: refreshed (only xsts again, SISU tokens still valid? they expire at 24h)
        clock.advance(2);
        a.xbl_header().unwrap();
        let xsts_calls = http
            .requests()
            .iter()
            .filter(|r| r.url.contains("xsts/authorize"))
            .count();
        assert_eq!(xsts_calls, 2);
    }

    #[test]
    fn valid_helper_edge_cases() {
        assert!(!valid(None, 0));
        assert!(valid(Some(1000), 1000 - SKEW - 1));
        assert!(!valid(Some(1000), 1000 - SKEW));
    }

    #[test]
    fn invalid_grant_clears_refresh_token_and_requires_sign_in() {
        let http = FakeHttp::new(|_| Response::new(400, r#"{"error":"invalid_grant"}"#));
        let (mut a, store) = manager(http, FakeClock::new(NOW), Some(logged_in_persist()));
        assert_eq!(a.xbl_header().unwrap_err(), AuthError::SignInRequired);
        assert!(store
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .msa_refresh
            .is_none());
        assert!(!a.has_login());
    }

    #[test]
    fn missing_refresh_token_requires_sign_in_without_network() {
        let http = FakeHttp::new(|_| panic!("no request expected"));
        let mut p = logged_in_persist();
        p.msa_refresh = None;
        let (mut a, _) = manager(http, FakeClock::new(NOW), Some(p));
        assert_eq!(a.xbl_header().unwrap_err(), AuthError::SignInRequired);
    }

    #[test]
    fn new_install_generates_and_saves_device_identity() {
        let (a, store) = manager(scripted(), FakeClock::new(NOW), None);
        let p = store.0.lock().unwrap().clone().unwrap();
        assert!(!p.device_id.is_empty() && p.msa_refresh.is_none());
        assert!(!a.has_login());
    }

    #[test]
    fn device_code_poll_waits_through_pending_and_slow_down() {
        let mut n = 0;
        let http = FakeHttp::new(move |r| {
            if r.url.contains("oauth20_connect") {
                return Response::new(
                    200,
                    r#"{"device_code":"DC","user_code":"ABCD1234","verification_uri":"https://www.microsoft.com/link","expires_in":900,"interval":5}"#,
                );
            }
            n += 1;
            match n {
                1 => Response::new(400, r#"{"error":"authorization_pending"}"#),
                2 => Response::new(400, r#"{"error":"slow_down"}"#),
                _ => Response::new(
                    200,
                    r#"{"access_token":"A","refresh_token":"R","expires_in":3600}"#,
                ),
            }
        });
        let clock = FakeClock::new(NOW);
        let (mut a, store) = manager(http, clock.clone(), None);
        let dc = a.device_code_start().unwrap();
        assert_eq!(dc.user_code, "ABCD1234");
        a.device_code_poll(&dc).unwrap();
        assert_eq!(*clock.sleeps.lock().unwrap(), vec![5, 5, 10]);
        assert_eq!(
            store
                .0
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .msa_refresh
                .as_deref(),
            Some("R")
        );
    }

    #[test]
    fn device_code_poll_times_out_and_reports_declined() {
        let http = FakeHttp::new(|_| Response::new(400, r#"{"error":"authorization_pending"}"#));
        let (mut a, _) = manager(http, FakeClock::new(NOW), None);
        let dc = DeviceCode {
            device_code: "x".into(),
            user_code: "y".into(),
            verification_uri: "u".into(),
            expires_in: 12,
            interval: 5,
        };
        assert_eq!(a.device_code_poll(&dc).unwrap_err(), AuthError::Expired);
        let http = FakeHttp::new(|_| Response::new(400, r#"{"error":"authorization_declined"}"#));
        let (mut a, _) = manager(http, FakeClock::new(NOW), None);
        assert!(matches!(a.device_code_poll(&dc), Err(AuthError::Denied(_))));
    }

    #[test]
    fn xsts_age_verification_error_is_mapped() {
        let http = FakeHttp::new(|r| {
            if r.url.contains("xsts/authorize") {
                Response::new(
                    401,
                    r#"{"XErr":2148916236,"Message":"","Redirect":"https://start.ui.xboxlive.com/AddChildToFamily"}"#,
                )
            } else {
                scripted_pass(r)
            }
        });
        let (mut a, _) = manager(http, FakeClock::new(NOW), Some(logged_in_persist()));
        assert_eq!(a.xbl_header().unwrap_err(), AuthError::AgeVerification);
    }

    fn scripted_pass(r: &Request) -> Response {
        let h = scripted();
        h.send(r.clone()).unwrap()
    }

    #[test]
    fn call_retries_once_with_a_fresh_token_on_401() {
        let mut first = true;
        let http = FakeHttp::new(move |r| {
            if r.url.contains("social.xboxlive.com") {
                if first {
                    first = false;
                    return Response::new(401, "");
                }
                return Response::new(200, "{}");
            }
            scripted_pass(r)
        });
        let (mut a, _) = manager(http.clone(), FakeClock::new(NOW), Some(logged_in_persist()));
        let r = a
            .call(Request::get("https://social.xboxlive.com/users/me/summary"))
            .unwrap();
        assert_eq!(r.status, 200);
        let calls: Vec<_> = http
            .requests()
            .into_iter()
            .filter(|r| r.url.contains("social.xboxlive.com"))
            .collect();
        assert_eq!(calls.len(), 2);
        assert_eq!(
            calls[0].get_header("Authorization"),
            Some("XBL3.0 x=UHS;XSTS-XBL")
        );
        assert_eq!(
            http.requests()
                .iter()
                .filter(|r| r.url.contains("xsts/authorize"))
                .count(),
            2
        );
    }

    #[test]
    fn jwt_claim_reads_payload() {
        assert_eq!(
            jwt_claim(&format!("MCToken {}", jwt(json!({"pmid": "abc"}))), "pmid").as_deref(),
            Some("abc")
        );
        assert_eq!(jwt_claim("garbage", "pmid"), None);
    }

    /// Returns a manager that already holds a valid Xbox token (for friend/session tests).
    pub fn preauthed(http: Arc<FakeHttp>, clock: Arc<FakeClock>) -> AuthManager {
        let (mut a, _) = manager(http, clock, Some(logged_in_persist()));
        a.xsts = Some(Xsts {
            token: "T".into(),
            uhs: "U".into(),
            exp: NOW + 100_000,
        });
        a.profile = Some(Profile {
            xuid: "2535400000000001".into(),
            gamertag: "TestTag".into(),
        });
        a.mc = Some(Tok {
            value: format!("MCToken {}", jwt(json!({"pmid": "PMID-1"}))),
            exp: NOW + 100_000,
        });
        a
    }
}
