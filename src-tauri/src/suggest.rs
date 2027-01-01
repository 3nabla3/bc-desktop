//! Suggests an account for a transaction, with a System One model in the user's own Ollama.

use crate::ledger::Ledger;
use crate::model::{Open, Txn};
use crate::{import, ledger, project};
use reqwest::{Client, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;
use tauri::ipc::Channel;

const OLLAMA: &str = "http://localhost:11434";
const MODEL: &str = "tev1:4b";
/// The first version with `/v1/systemone` for this model.
const MINIMUM_VERSION: [u32; 3] = [0, 35, 0];

const STATUS_TIMEOUT: Duration = Duration::from_secs(5);
/// On a laptop CPU with 40 accounts, a request takes 55 seconds, and the first one, which
/// loads the model, 61.
const TIMEOUT: Duration = Duration::from_secs(120);

const MAX_PAST_CHOICES: usize = 8;
const INSTRUCTIONS: &str = "This transaction is from the statement of my account \
    statement_account. Merchant names are often abbreviated, truncated or in French. \
    my_past_choices shows how I categorized earlier transactions with the same description; \
    follow them unless this one is clearly different. Which account does it belong to?";

/// The choice for money moved between the user's own accounts.
const TRANSFER: &str = "Transfer";
const CATEGORY_INSTRUCTIONS: &str = "This transaction is from the statement of my account \
    statement_account. Merchant names are often abbreviated, truncated or in French. \
    Which category does it belong to?";

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ready,
    ModelMissing,
    /// Not found, not running or too old.
    OllamaMissing,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DownloadProgress {
    pub completed: u64,
    pub total: u64,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    pub choice: String,
    pub confidence: f64,
    pub probabilities: BTreeMap<String, f64>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestError {
    ModelMissing,
    Failed(String),
}

#[tauri::command]
pub async fn suggestion_status() -> Status {
    status(OLLAMA).await.unwrap_or(Status::OllamaMissing)
}

#[tauri::command]
pub async fn download_model(on_progress: Channel<DownloadProgress>) -> Result<(), String> {
    download(OLLAMA, |progress| {
        // Fails only once the window is gone.
        let _ = on_progress.send(progress);
    })
    .await
}

/// `account` is the statement's own. `picks` are the rows of this import categorized so far,
/// with the picked posting. None when no account is left to suggest.
#[tauri::command]
pub async fn suggest(
    project: String,
    transaction: Txn,
    account: String,
    accounts: Vec<String>,
    picks: Vec<Txn>,
) -> Result<Option<Suggestion>, SuggestError> {
    let project = project::load(Path::new(&project)).map_err(SuggestError::Failed)?;
    let ledger = ledger::load(&project.ledger_path());
    match request_body(&ledger, &transaction, &account, &accounts, &picks) {
        Some(body) => ask(OLLAMA, &body, TIMEOUT).await.map(Some),
        None => Ok(None),
    }
}

/// Sorts a transaction of the statement of `account` into `categories` (name, description), or
/// "Transfer". For setup, before a project exists.
#[tauri::command]
pub async fn suggest_category(
    transaction: Txn,
    account: String,
    categories: BTreeMap<String, String>,
) -> Result<Suggestion, SuggestError> {
    let body = category_body(&transaction, &account, categories)
        .ok_or_else(|| SuggestError::Failed("The transaction has no amount.".into()))?;
    ask(OLLAMA, &body, TIMEOUT).await
}

/// Without a proxy, so transactions can't leave the machine.
fn client() -> Result<Client, String> {
    // The updater leaves reqwest without a TLS provider, and building a client then panics.
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        // Fails only if another thread just installed one.
        #[expect(
            deprecated,
            reason = "the updater's provider, and Ollama is plain HTTP"
        )]
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    Client::builder()
        .no_proxy()
        .build()
        .map_err(|e| e.to_string())
}

fn explain(error: reqwest::Error) -> String {
    if error.is_timeout() {
        "Ollama took too long to answer.".into()
    } else if error.is_connect() {
        "Ollama isn't running.".into()
    } else {
        format!("The request to Ollama failed: {error}")
    }
}

/// The message of a response that isn't a success.
async fn refusal(response: Response) -> String {
    let status = response.status();
    let body: Value = response.json().await.unwrap_or_default();
    let reason = body["error"]
        .as_str()
        .map_or(status.to_string(), String::from);
    format!("Ollama answered: {reason}")
}

async fn status(base: &str) -> Result<Status, String> {
    let client = client()?;
    let get = async |path: &str| -> Result<Value, String> {
        let request = client.get(format!("{base}{path}")).timeout(STATUS_TIMEOUT);
        let response = request.send().await.map_err(explain)?;
        response.json().await.map_err(explain)
    };
    let version = get("/api/version").await?;
    if !version["version"].as_str().is_some_and(is_supported) {
        return Ok(Status::OllamaMissing);
    }
    let tags = get("/api/tags").await?;
    let has_model = tags["models"]
        .as_array()
        .is_some_and(|models| models.iter().any(|model| model["name"] == MODEL));
    Ok(if has_model {
        Status::Ready
    } else {
        Status::ModelMissing
    })
}

fn is_supported(version: &str) -> bool {
    let numbers: Option<Vec<u32>> = version
        .split(['.', '-', '+'])
        .take(3)
        .map(|number| number.parse().ok())
        .collect();
    numbers.is_some_and(|numbers| numbers[..] >= MINIMUM_VERSION[..])
}

#[derive(Deserialize)]
struct PullLine {
    status: Option<String>,
    error: Option<String>,
    digest: Option<String>,
    total: Option<u64>,
    completed: Option<u64>,
}

async fn download(base: &str, report: impl Fn(DownloadProgress)) -> Result<(), String> {
    let request = client()?.post(format!("{base}/api/pull"));
    let mut response = request
        .json(&json!({ "model": MODEL }))
        .send()
        .await
        .map_err(explain)?;
    if !response.status().is_success() {
        return Err(refusal(response).await);
    }
    // (completed, total) of each layer.
    let mut layers: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    // A chunk can end anywhere, also inside a character.
    let mut buffer: Vec<u8> = vec![];
    while let Some(chunk) = response.chunk().await.map_err(explain)? {
        buffer.extend_from_slice(&chunk);
        while let Some(end) = buffer.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = buffer.drain(..=end).collect();
            let line: PullLine = serde_json::from_slice(&line).map_err(|e| e.to_string())?;
            if let Some(error) = line.error {
                return Err(format!("The model could not be downloaded: {error}"));
            }
            if line.status.as_deref() == Some("success") {
                return Ok(());
            }
            if let (Some(digest), Some(total)) = (line.digest, line.total) {
                layers.insert(digest, (line.completed.unwrap_or(0), total));
                report(DownloadProgress {
                    completed: layers.values().map(|(completed, _)| completed).sum(),
                    total: layers.values().map(|(_, total)| total).sum(),
                });
            }
        }
    }
    Err("The model download stopped before the end.".into())
}

fn payee(transaction: &Txn) -> &str {
    transaction.payee.as_deref().unwrap_or("")
}

/// What the model is told about a transaction, other than its amount.
fn describe(transaction: &Txn) -> Map<String, Value> {
    let narration = transaction.narration.as_str();
    let fields = match payee(transaction) {
        "" => {
            let location = transaction.meta.get("location").map_or("", String::as_str);
            [("merchant", narration), ("location", location)]
        }
        payee => [("counterparty", payee), ("description", narration)],
    };
    fields
        .into_iter()
        .map(|(name, value)| (name.to_string(), value.into()))
        .collect()
}

/// `describe`, with the amount and its direction. None without an amount.
fn describe_with_amount(transaction: &Txn) -> Option<Map<String, Value>> {
    let amount = transaction.postings.first()?.amount.as_ref()?;
    let kind = match amount.number.is_sign_negative() {
        true => "money out",
        false => "money in",
    };
    let mut described = describe(transaction);
    described.insert("kind".into(), kind.into());
    described.insert(
        "amount".into(),
        format!("{} {}", amount.number.abs(), amount.currency).into(),
    );
    Some(described)
}

/// How the last transactions like this one were categorized, most recent last.
fn past_choices(
    ledger: &Ledger,
    transaction: &Txn,
    accounts: &[&String],
    picks: &[Txn],
) -> Vec<Value> {
    let mut in_ledger: Vec<&Txn> = ledger.txns.iter().collect();
    in_ledger.sort_by_key(|past| past.date);
    let choices: Vec<Value> = in_ledger
        .into_iter()
        .chain(picks)
        .filter(|past| payee(past) == payee(transaction) && past.narration == transaction.narration)
        .filter_map(|past| match &past.postings[..] {
            // The first posting is the statement's own. More than two is a split.
            [_, picked] if accounts.contains(&&picked.account) => {
                let mut choice = describe(past);
                choice.insert("account".into(), picked.account.as_str().into());
                Some(choice.into())
            }
            _ => None,
        })
        .collect();
    choices[choices.len().saturating_sub(MAX_PAST_CHOICES)..].to_vec()
}

/// None when no account is left to suggest.
fn request_body(
    ledger: &Ledger,
    transaction: &Txn,
    account: &str,
    accounts: &[String],
    picks: &[Txn],
) -> Option<Value> {
    let description = |account: &str| {
        let is_account = |open: &&Open| open.account == account;
        ledger
            .opens
            .iter()
            .find(is_account)
            .and_then(|open| open.meta.get("description"))
    };
    let accounts: Vec<&String> = accounts
        .iter()
        .filter(|account| *account != import::UNCATEGORIZED)
        .collect();
    if accounts.is_empty() {
        return None;
    }
    let criteria: BTreeMap<&String, Option<&String>> = accounts
        .iter()
        .map(|account| (*account, description(account)))
        .collect();
    Some(json!({
        "model": MODEL,
        "state": {
            "transaction": describe_with_amount(transaction)?,
            "statement_account": { "name": account, "description": description(account) },
            "my_past_choices": past_choices(ledger, transaction, &accounts, picks),
        },
        "questions": {
            "category": {
                "type": "choice",
                "instructions": INSTRUCTIONS,
                "criteria": criteria,
            },
        },
    }))
}

/// None when the transaction has no amount.
fn category_body(
    transaction: &Txn,
    account: &str,
    mut categories: BTreeMap<String, String>,
) -> Option<Value> {
    categories.insert(
        TRANSFER.into(),
        "Money moved between my own accounts, such as a credit card payment".into(),
    );
    Some(json!({
        "model": MODEL,
        "state": {
            "transaction": describe_with_amount(transaction)?,
            "statement_account": account,
        },
        "questions": {
            "category": {
                "type": "choice",
                "instructions": CATEGORY_INSTRUCTIONS,
                "criteria": categories,
            },
        },
    }))
}

#[derive(Deserialize)]
struct Answers {
    category: Suggestion,
}

#[derive(Deserialize)]
struct Answered {
    answers: Answers,
}

async fn ask(base: &str, body: &Value, timeout: Duration) -> Result<Suggestion, SuggestError> {
    let failed = |error| SuggestError::Failed(explain(error));
    let request = client()
        .map_err(SuggestError::Failed)?
        .post(format!("{base}/v1/systemone"));
    let response = request
        .json(body)
        .timeout(timeout)
        .send()
        .await
        .map_err(failed)?;
    match response.status() {
        StatusCode::NOT_FOUND => Err(SuggestError::ModelMissing),
        status if status.is_success() => {
            let answered: Answered = response.json().await.map_err(failed)?;
            Ok(answered.answers.category)
        }
        _ => Err(SuggestError::Failed(refusal(response).await)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Amount, Posting};
    use chrono::NaiveDate;
    use rust_decimal::Decimal;
    use std::cell::RefCell;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use tauri::async_runtime::block_on;

    fn transaction(day: u32, payee: Option<&str>, narration: &str, others: &[&str]) -> Txn {
        let amount = Amount::new(Decimal::new(-1250, 2), "CAD");
        let own = Posting::new("Liabilities:Visa", Some(amount));
        let others = others.iter().map(|account| Posting::new(account, None));
        Txn {
            date: NaiveDate::from_ymd_opt(2026, 3, day).unwrap(),
            flag: '*',
            payee: payee.map(String::from),
            narration: narration.into(),
            meta: BTreeMap::new(),
            postings: [own].into_iter().chain(others).collect(),
        }
    }

    fn open(account: &str, description: Option<&str>) -> Open {
        Open {
            date: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            account: account.into(),
            currencies: vec![],
            meta: description
                .map(|text| ("description".into(), text.into()))
                .into_iter()
                .collect(),
        }
    }

    fn names(accounts: &[&str]) -> Vec<String> {
        accounts.iter().map(|account| account.to_string()).collect()
    }

    /// Answers one connection per response, in order.
    fn serve(responses: &[(&str, &str)]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let responses: Vec<String> = responses
            .iter()
            .map(|(status, body)| {
                let length = body.len();
                format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}")
            })
            .collect();
        std::thread::spawn(move || {
            responses.iter().for_each(|response| {
                let (mut stream, _) = listener.accept().unwrap();
                let _ = stream.read(&mut [0; 65536]).unwrap();
                stream.write_all(response.as_bytes()).unwrap();
            });
        });
        base
    }

    #[test]
    fn past_choices_are_the_last_simple_ones() {
        let food = "Expenses:Food";
        let accounts = names(&[food, "Expenses:Fun"]);
        let accounts: Vec<&String> = accounts.iter().collect();
        let current = transaction(20, None, "SHOP", &[]);
        let ledger = |txns| Ledger {
            txns,
            ..Ledger::default()
        };
        let picked = |ledger: &Ledger, picks: &[Txn]| -> Vec<String> {
            past_choices(ledger, &current, &accounts, picks)
                .iter()
                .map(|choice| choice["account"].as_str().unwrap().to_string())
                .collect()
        };

        let left_out = ledger(vec![
            transaction(1, None, "SHOP", &[food, "Expenses:Fun"]),
            transaction(1, None, "SHOP", &[import::UNCATEGORIZED]),
            transaction(1, None, "SHOP", &["Expenses:Closed"]),
            transaction(1, None, "SHOP", &[]),
            transaction(1, None, "SHOP 2", &[food]),
            transaction(1, Some("Payee"), "SHOP", &[food]),
        ]);
        assert!(picked(&left_out, &[]).is_empty());

        // Out of order in the ledger, and an empty payee is a missing one.
        let many: Vec<Txn> = (2..=9)
            .rev()
            .map(|day| transaction(day, Some(""), "SHOP", &[food]))
            .chain([transaction(1, None, "SHOP", &["Expenses:Fun"])])
            .collect();
        let many = ledger(many);
        assert_eq!(picked(&many, &[]), vec![food; 8]);
        let pick = transaction(1, None, "SHOP", &["Expenses:Fun"]);
        assert_eq!(
            picked(&many, &[pick]),
            [vec![food; 7], vec!["Expenses:Fun"]].concat()
        );
    }

    #[test]
    fn builds_the_request() {
        let ledger = Ledger {
            opens: vec![
                open("Liabilities:Visa", Some("Credit card")),
                open("Expenses:Food", Some("Groceries")),
                open("Expenses:Fun", None),
            ],
            ..Ledger::default()
        };
        let accounts = names(&["Expenses:Food", "Expenses:Fun", import::UNCATEGORIZED]);
        let mut current = transaction(20, None, "SHOP", &[]);
        current.meta.insert("location".into(), "Town".into());
        let pick = transaction(2, None, "SHOP", &["Expenses:Food"]);
        let build = |current: &Txn, accounts: &[String]| {
            request_body(
                &ledger,
                current,
                "Liabilities:Visa",
                accounts,
                std::slice::from_ref(&pick),
            )
        };
        let body = build(&current, &accounts).unwrap();
        assert_eq!(body["model"], MODEL);
        assert_eq!(
            body["state"],
            json!({
                "transaction": {
                    "merchant": "SHOP", "location": "Town",
                    "kind": "money out", "amount": "12.50 CAD",
                },
                "statement_account": { "name": "Liabilities:Visa", "description": "Credit card" },
                "my_past_choices": [
                    { "merchant": "SHOP", "location": "", "account": "Expenses:Food" },
                ],
            })
        );
        let question = &body["questions"]["category"];
        assert_eq!(question["type"], "choice");
        assert_eq!(
            question["criteria"],
            json!({ "Expenses:Food": "Groceries", "Expenses:Fun": null })
        );

        let with_payee = transaction(20, Some("Payee"), "SHOP", &[]);
        let body = build(&with_payee, &accounts).unwrap();
        assert_eq!(body["state"]["transaction"]["counterparty"], "Payee");
        assert_eq!(body["state"]["transaction"]["description"], "SHOP");

        assert_eq!(build(&current, &names(&[import::UNCATEGORIZED])), None);
    }

    #[test]
    fn builds_the_category_request() {
        let categories = BTreeMap::from([("Expenses:Food".into(), "Groceries".into())]);
        let mut current = transaction(20, None, "SHOP", &[]);
        let body = category_body(&current, "Liabilities:Visa", categories.clone()).unwrap();
        assert_eq!(body["model"], MODEL);
        assert_eq!(
            body["state"],
            json!({
                "transaction": {
                    "merchant": "SHOP", "location": "",
                    "kind": "money out", "amount": "12.50 CAD",
                },
                "statement_account": "Liabilities:Visa",
            })
        );
        let question = &body["questions"]["category"];
        assert_eq!(question["type"], "choice");
        assert_eq!(question["criteria"]["Expenses:Food"], "Groceries");
        assert!(question["criteria"][TRANSFER].is_string());

        current.postings[0].amount = None;
        assert_eq!(
            category_body(&current, "Liabilities:Visa", categories),
            None
        );
    }

    #[test]
    fn checks_the_version() {
        ["0.35.0", "0.35.0-rc1", "0.40.15", "1.0.0"]
            .into_iter()
            .for_each(|version| assert!(is_supported(version), "{version}"));
        ["0.34.9", "0.9.0", "0.0.0", "", "unknown"]
            .into_iter()
            .for_each(|version| assert!(!is_supported(version), "{version}"));
    }

    #[test]
    fn reads_the_status() {
        let found = |version: &str, tags: &str| {
            let base = serve(&[("200 OK", version), ("200 OK", tags)]);
            block_on(status(&base))
        };
        let version = r#"{"version":"0.40.15"}"#;
        let tags = r#"{"models":[{"name":"other:latest"},{"name":"tev1:4b"}]}"#;
        assert_eq!(found(version, tags), Ok(Status::Ready));
        assert_eq!(found(version, r#"{"models":[]}"#), Ok(Status::ModelMissing));
        assert_eq!(
            found(r#"{"version":"0.34.0"}"#, tags),
            Ok(Status::OllamaMissing)
        );
    }

    #[test]
    fn reads_the_download() {
        let run = |status: &str, body: &str| {
            let reported = RefCell::new(vec![]);
            let base = serve(&[(status, body)]);
            let outcome = block_on(download(&base, |progress| {
                reported
                    .borrow_mut()
                    .push((progress.completed, progress.total));
            }));
            (outcome, reported.into_inner())
        };
        let layers = concat!(
            "{\"status\":\"pulling manifest\"}\n",
            "{\"status\":\"pulling a\",\"digest\":\"a\",\"total\":10}\n",
            "{\"status\":\"pulling a\",\"digest\":\"a\",\"total\":10,\"completed\":10}\n",
            "{\"status\":\"pulling b\",\"digest\":\"b\",\"total\":5,\"completed\":1}\n",
        );
        let progress = vec![(0, 10), (10, 10), (11, 15)];
        assert_eq!(
            run("200 OK", &format!("{layers}{{\"status\":\"success\"}}\n")),
            (Ok(()), progress.clone())
        );
        assert_eq!(
            run("200 OK", &format!("{layers}{{\"error\":\"disk full\"}}\n")),
            (
                Err("The model could not be downloaded: disk full".into()),
                progress
            )
        );
        assert!(run("200 OK", layers).0.is_err(), "cut short");
        assert_eq!(
            run("500 Internal Server Error", r#"{"error":"broken"}"#).0,
            Err("Ollama answered: broken".into())
        );
    }

    #[test]
    fn reads_the_answer() {
        let run = |status: &str, body: &str| {
            let base = serve(&[(status, body)]);
            block_on(ask(&base, &json!({}), TIMEOUT))
        };
        let answer = r#"{"answers":{"category":{"type":"choice","choice":"Expenses:Food",
            "probabilities":{"Expenses:Food":0.9,"Expenses:Fun":0.1},"confidence":0.8}}}"#;
        let suggestion = run("200 OK", answer).unwrap();
        assert_eq!(suggestion.choice, "Expenses:Food");
        assert_eq!(suggestion.confidence, 0.8);
        assert_eq!(suggestion.probabilities["Expenses:Fun"], 0.1);
        assert_eq!(
            run("404 Not Found", r#"{"error":"model not found"}"#),
            Err(SuggestError::ModelMissing)
        );
        assert_eq!(
            run("400 Bad Request", r#"{"error":"bad"}"#),
            Err(SuggestError::Failed("Ollama answered: bad".into()))
        );
    }

    #[test]
    fn explains_a_stopped_or_slow_ollama() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let run = |timeout| block_on(ask(&base, &json!({}), timeout));
        let failed = |text: &str| Err(SuggestError::Failed(text.into()));
        // Connects, but nobody answers.
        assert_eq!(
            run(Duration::from_millis(100)),
            failed("Ollama took too long to answer.")
        );
        drop(listener);
        // Windows retries a refused connection for about 2 seconds.
        assert_eq!(
            run(Duration::from_secs(10)),
            failed("Ollama isn't running.")
        );
    }
}
