//! What the errors of the services mean.

use crate::http::TIMED_OUT;
use gf_contracts::{ErrorCode, ErrorInfo};
use serde_json::Value;
use std::time::Duration;

/// Holds nothing that a service wrote, because some repeat the key.
#[derive(Debug, PartialEq)]
pub enum Failure {
    Final(ErrorInfo),
    /// May pass, after the pause that the service asks for.
    Passing(ErrorInfo, Option<Duration>),
    /// The service does not accept the request, which may be due to something that it does not
    /// know. The code is for when nothing simpler helps.
    Refused(ErrorCode),
}

impl From<ErrorInfo> for Failure {
    fn from(error: ErrorInfo) -> Self {
        Self::Final(error)
    }
}

pub fn sending(error: ErrorInfo) -> Failure {
    if error.code == ErrorCode::Network && error.os_code != Some(TIMED_OUT) {
        Failure::Passing(error, None)
    } else {
        Failure::Final(error)
    }
}

pub fn of_status(status: u16, body: &Value, pause: Option<Duration>) -> Failure {
    if let Some(code) = known(body) {
        return Failure::Final(code.into());
    }
    let passing = |code: ErrorCode| Failure::Passing(code.into(), pause);
    match status {
        401 | 403 => Failure::Final(ErrorCode::Unauthorized.into()),
        402 => Failure::Final(ErrorCode::QuotaExceeded.into()),
        413 => Failure::Final(ErrorCode::TooLarge.into()),
        429 | 503 | 529 => passing(ErrorCode::RateLimited),
        408 | 500 | 502 | 504 | 520..=524 => passing(ErrorCode::Network),
        // Redirects are not followed, and the proxy may want its own credentials.
        300..=399 | 407 => Failure::Final(ErrorCode::Network.into()),
        404 => Failure::Refused(ErrorCode::ModelMissing),
        _ => Failure::Refused(ErrorCode::Internal),
    }
}

/// An error that arrives in the middle of an answer.
pub fn of_event(event: &Value) -> Option<Failure> {
    let failed = event["type"] == "error"
        || !event["error"].is_null()
        || !event["response"]["error"].is_null();
    failed.then(|| {
        let status = event["error"]["code"].as_u64().unwrap_or_default();
        let status = u16::try_from(status)
            .ok()
            .filter(|s| (400..600).contains(s));
        let named = || names(event).iter().find_map(|name| status_of(name));
        of_status(status.or_else(named).unwrap_or(500), event, None)
    })
}

/// The status that belongs to the name of an error. Others are a problem of the service.
fn status_of(name: &str) -> Option<u16> {
    Some(match name {
        "invalid_request" | "invalid_request_error" | "parameter_unknown" => 400,
        "authentication" | "authentication_error" => 401,
        "permission_denied" | "permission_error" => 403,
        "not_found" | "not_found_error" => 404,
        "request_too_large" => 413,
        "rate_limit_exceeded" | "rate_limit_error" | "too_many_requests" | "slow_down" => 429,
        "overloaded_error"
        | "service_unavailable"
        | "service_unavailable_error"
        | "server_is_overloaded" => 503,
        _ => return None,
    })
}

/// Errors that a service names more precisely than by the status.
fn known(body: &Value) -> Option<ErrorCode> {
    names(body).iter().find_map(|name| {
        Some(match name.as_str() {
            "insufficient_quota"
            | "credit_balance_exhausted"
            | "billing_error"
            | "enforced_spend_limit_reached"
            | "arrearage"
            | "throttling.allocationquota"
            | "exceeded_current_quota_error"
            | "quota_exceeded"
            | "payment_required"
            // GLM: no balance, plan expired or without the model, limits for days.
            | "1113" | "1308" | "1309" | "1310" | "1311" | "1314" | "1316" | "1317" | "1318"
            | "1319" | "1320" | "1321" => ErrorCode::QuotaExceeded,
            name if name.ends_with("_spend_limit_exceeded")
                || name.ends_with("_usage_limit_exceeded") =>
            {
                ErrorCode::QuotaExceeded
            }
            "api_key_invalid" | "invalid_api_key" => ErrorCode::Unauthorized,
            "model_not_found" | "modelnotfound" | "1211" => ErrorCode::ModelMissing,
            // The last one is of llama-server.
            "context_length_exceeded" | "1261" | "exceed_context_size_error" => {
                ErrorCode::TooLarge
            }
            // The service does not want to answer this.
            "content_filter"
            | "data_inspection_failed"
            | "datainspectionfailed"
            | "1301"
            | "invalid_prompt"
            | "bio_policy"
            | "image_content_policy_violation"
            | "misalignment_policy_violation"
            | "safety"
            | "recitation"
            | "language"
            | "prohibited_content"
            | "spii"
            | "blocklist"
            | "content_blocked" => ErrorCode::Internal,
            _ => return None,
        })
    })
}

/// Every service has its own place for the name of an error, but they share a few keys.
fn names(body: &Value) -> Vec<String> {
    let mut names = Vec::new();
    collect(body, &mut names);
    names
}

fn collect(value: &Value, names: &mut Vec<String>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| collect(item, names)),
        Value::Object(fields) => {
            for (key, value) in fields {
                if let ("code" | "type" | "reason" | "error_code", Value::String(name)) =
                    (key.as_str(), value)
                {
                    names.push(name.to_lowercase());
                } else {
                    collect(value, names);
                }
            }
        }
        _ => {}
    }
}
