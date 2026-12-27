use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::Json;
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};

use crate::wifi::netinfo::token_matches;
use crate::wifi::server::AppState;

const MAX_PIN_ATTEMPTS: u32 = 5;
const LOCKOUT_SECS: u64 = 30;

const PIN_PAGE_HTML: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover">
<title>LanWarp — Enter PIN</title>
<style>
*{box-sizing:border-box}
body{margin:0;min-height:100vh;display:grid;place-items:center;background:#0b0f17;color:#edf2f7;font-family:system-ui,-apple-system,sans-serif;padding:16px}
.card{width:100%;max-width:340px;background:#141b26;border:1px solid #2a364a;border-radius:14px;padding:24px;text-align:center}
.badge{width:46px;height:46px;border-radius:12px;margin:0 auto 12px;display:grid;place-items:center;font-weight:800;font-family:ui-monospace,monospace;background:linear-gradient(135deg,#0284c7,#38bdf8);color:#06131f}
h1{margin:0;font-size:1.25rem}
p{margin:6px 0 18px;color:#94a3b8;font-size:0.86rem}
input{width:100%;padding:12px;font-size:1.6rem;letter-spacing:0.45em;text-align:center;font-family:ui-monospace,monospace;background:#0b0f17;color:#edf2f7;border:1px solid #2a364a;border-radius:10px;outline:none}
input:focus{border-color:#38bdf8}
button{width:100%;margin-top:12px;padding:11px;border:none;border-radius:10px;background:#38bdf8;color:#06131f;font-size:0.95rem;font-weight:700;cursor:pointer}
button:disabled{opacity:0.6;cursor:not-allowed}
.err{margin:12px 0 0;color:#f87171;font-size:0.84rem;min-height:1.1em}
</style>
</head>
<body>
<form class="card" id="pin-form">
  <div class="badge">LW</div>
  <h1>LanWarp</h1>
  <p>Enter the 4-digit PIN shown on the other device</p>
  <input id="pin-input" type="text" inputmode="numeric" pattern="[0-9]*" maxlength="4" autocomplete="one-time-code" placeholder="0000" autofocus required>
  <button type="submit" id="pin-btn">Unlock</button>
  <div class="err" id="pin-err"></div>
</form>
<script>
const form=document.getElementById("pin-form"),inp=document.getElementById("pin-input"),btn=document.getElementById("pin-btn"),err=document.getElementById("pin-err");
form.addEventListener("submit",async(e)=>{
  e.preventDefault();
  err.textContent="";
  const pin=inp.value.trim();
  if(!/^\d{4}$/.test(pin)){err.textContent="Enter a 4-digit PIN.";return;}
  btn.disabled=true;
  try{
    const r=await fetch("/auth/pin",{method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify({pin})});
    const d=await r.json().catch(()=>({}));
    if(r.ok&&d.redirect){window.location.replace(d.redirect);return;}
    err.textContent=d.error||"Wrong PIN.";
    inp.select();
  }catch(_){err.textContent="Connection error. Try again.";}
  finally{btn.disabled=false;}
});
</script>
</body>
</html>"#;

/// Generates a random zero-padded 4-digit numeric PIN (`0000`..=`9999`).
pub fn generate_pin() -> String {
    let value = OsRng.next_u32() % 10_000;
    format!("{value:04}")
}

#[derive(Debug, Default)]
struct PinRateLimit {
    failures: u32,
    locked_until: Option<Instant>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PinError {
    Invalid(u32),
    Locked(u64),
}

/// Rate-limited 4-digit PIN verifier guarding the short `/` URL.
#[derive(Clone)]
pub struct PinGate {
    pin: String,
    state: Arc<Mutex<PinRateLimit>>,
}

impl PinGate {
    pub fn new(pin: String) -> Self {
        Self {
            pin,
            state: Arc::new(Mutex::new(PinRateLimit::default())),
        }
    }

    pub fn pin(&self) -> &str {
        &self.pin
    }

    pub fn verify(&self, candidate: &str) -> Result<(), PinError> {
        let now = Instant::now();
        let mut guard = self.state.lock().expect("pin limiter mutex poisoned");
        if let Some(until) = guard.locked_until {
            if now < until {
                let secs = until.duration_since(now).as_secs().max(1);
                return Err(PinError::Locked(secs));
            }
            guard.locked_until = None;
            guard.failures = 0;
        }
        if token_matches(&self.pin, candidate.trim()) {
            guard.failures = 0;
            return Ok(());
        }
        guard.failures += 1;
        if guard.failures >= MAX_PIN_ATTEMPTS {
            guard.locked_until = Some(now + Duration::from_secs(LOCKOUT_SECS));
            guard.failures = 0;
            return Err(PinError::Locked(LOCKOUT_SECS));
        }
        Err(PinError::Invalid(MAX_PIN_ATTEMPTS - guard.failures))
    }
}

#[derive(Deserialize)]
pub struct PinVerifyRequest {
    pub pin: String,
}

#[derive(Serialize)]
struct PinOkResponse {
    redirect: String,
}

#[derive(Serialize)]
struct PinErrResponse {
    error: String,
}

pub async fn serve_pin_page() -> Html<&'static str> {
    Html(PIN_PAGE_HTML)
}

pub async fn verify_pin_post(
    State(state): State<AppState>,
    Json(body): Json<PinVerifyRequest>,
) -> Response {
    match state.pin_gate.verify(&body.pin) {
        Ok(()) => (
            StatusCode::OK,
            Json(PinOkResponse {
                redirect: format!("/s/{}", state.token),
            }),
        )
            .into_response(),
        Err(PinError::Invalid(rem)) => (
            StatusCode::FORBIDDEN,
            Json(PinErrResponse {
                error: format!("Wrong PIN. {rem} tries left."),
            }),
        )
            .into_response(),
        Err(PinError::Locked(secs)) => (
            StatusCode::TOO_MANY_REQUESTS,
            Json(PinErrResponse {
                error: format!("Too many tries. Wait {secs}s."),
            }),
        )
            .into_response(),
    }
}
