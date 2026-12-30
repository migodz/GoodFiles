//! What the errors of the services mean.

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
    if error.code == ErrorCode::Network {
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
        let busy = [
            "overloaded_error",
            "rate_limit_error",
            "rate_limit_exceeded",
        ];
        match known(event) {
            Some(code) => Failure::Final(code.into()),
            None if (400..600).contains(&status) => of_status(status as u16, event, None),
            None if names(event)
                .iter()
                .any(|name| busy.contains(&name.as_str())) =>
            {
                Failure::Passing(ErrorCode::RateLimited.into(), None)
            }
            None => Failure::Passing(ErrorCode::Network.into(), None),
        }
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
            // GLM: no balance, plan expired or without the model, limits for days.
            | "1113" | "1308" | "1309" | "1310" | "1311" | "1314" | "1316" | "1317" | "1318"
            | "1319" | "1320" | "1321" => ErrorCode::QuotaExceeded,
            name if name.ends_with("_spend_limit_exceeded") => ErrorCode::QuotaExceeded,
            "api_key_invalid" | "invalid_api_key" => ErrorCode::Unauthorized,
            "model_not_found" | "modelnotfound" | "1211" => ErrorCode::ModelMissing,
            "context_length_exceeded" | "1261" => ErrorCode::TooLarge,
            // The service does not want to answer this.
            "content_filter" | "data_inspection_failed" | "datainspectionfailed" | "1301" => {
                ErrorCode::Internal
            }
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
