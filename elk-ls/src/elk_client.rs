use anyhow::{anyhow, Result};
use base64::Engine;
use serde::Deserialize;
use std::time::{Duration, Instant};

#[derive(Debug, Deserialize, Clone, Default)]
pub struct Config {
    /// Base URL of the Elasticsearch (or Kibana) endpoint, e.g.
    /// "https://localhost:9200". Required.
    pub url: Option<String>,
    /// Optional separate Kibana base URL, used for requests whose path
    /// starts with "/api/" (Kibana's saved-objects / status APIs live
    /// under a different port than Elasticsearch in most deployments).
    pub kibana_url: Option<String>,
    pub auth: Option<Auth>,
    /// Skip TLS verification — handy for local dev clusters with
    /// self-signed certs. Never enable this against production.
    #[serde(default)]
    pub insecure_skip_tls_verify: bool,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Auth {
    ApiKey { value: String },
    Basic { username: String, password: String },
    CloudId { cloud_id: String, api_key: String },
}

pub struct ElkClient {
    http: reqwest::blocking::Client,
    config: Config,
}

pub struct RequestResult {
    pub status: u16,
    pub duration: Duration,
    pub body_pretty: String,
}

impl ElkClient {
    pub fn new(config: Config) -> Result<Self> {
        let http = reqwest::blocking::Client::builder()
            .danger_accept_invalid_certs(config.insecure_skip_tls_verify)
            .build()?;
        Ok(Self { http, config })
    }

    fn base_url_for(&self, path: &str) -> Result<String> {
        if path.starts_with("/api/") {
            if let Some(k) = &self.config.kibana_url {
                return Ok(k.clone());
            }
        }
        if let Some(cid) = self.config.auth.as_ref().and_then(|a| match a {
            Auth::CloudId { cloud_id, .. } => Some(cloud_id.clone()),
            _ => None,
        }) {
            return decode_cloud_id(&cid);
        }
        self.config
            .url
            .clone()
            .ok_or_else(|| anyhow!("no `url` configured for elk-ls (set it in Zed settings.json under lsp.elk-ls.initialization_options)"))
    }

    pub fn execute(&self, method: &str, path: &str, body: Option<&str>) -> Result<RequestResult> {
        let base = self.base_url_for(path)?;
        let url = format!("{}{}", base.trim_end_matches('/'), path);

        let method: reqwest::Method = method.parse()?;
        let mut req = self.http.request(method, &url);
        req = req.header("Content-Type", "application/json");
        req = req.header("kbn-xsrf", "true"); // harmless no-op against ES, required by Kibana

        req = match &self.config.auth {
            Some(Auth::ApiKey { value }) => req.header("Authorization", format!("ApiKey {value}")),
            Some(Auth::CloudId { api_key, .. }) => req.header("Authorization", format!("ApiKey {api_key}")),
            Some(Auth::Basic { username, password }) => req.basic_auth(username, Some(password)),
            None => req,
        };

        if let Some(b) = body {
            req = req.body(b.to_string());
        }

        let start = Instant::now();
        let resp = req.send()?;
        let status = resp.status().as_u16();
        let text = resp.text()?;
        let duration = start.elapsed();

        let body_pretty = match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(v) => serde_json::to_string_pretty(&v)?,
            Err(_) => text,
        };

        Ok(RequestResult { status, duration, body_pretty })
    }

    /// Fetches live index names for completion, e.g. `GET /_cat/indices?format=json`.
    pub fn list_indices(&self) -> Result<Vec<String>> {
        let r = self.execute("GET", "/_cat/indices?format=json", None)?;
        let parsed: Vec<serde_json::Value> = serde_json::from_str(&r.body_pretty)?;
        Ok(parsed
            .into_iter()
            .filter_map(|v| v.get("index").and_then(|i| i.as_str()).map(str::to_string))
            .collect())
    }

    /// Fetches field names for a given index, for completion inside query bodies.
    pub fn list_fields(&self, index: &str) -> Result<Vec<String>> {
        let path = format!("/{index}/_mapping");
        let r = self.execute("GET", &path, None)?;
        let parsed: serde_json::Value = serde_json::from_str(&r.body_pretty)?;
        let mut fields = Vec::new();
        if let Some(obj) = parsed.as_object() {
            for (_idx_name, idx_body) in obj {
                if let Some(props) = idx_body
                    .get("mappings")
                    .and_then(|m| m.get("properties"))
                    .and_then(|p| p.as_object())
                {
                    fields.extend(props.keys().cloned());
                }
            }
        }
        fields.sort();
        fields.dedup();
        Ok(fields)
    }
}

/// Elastic Cloud IDs are `name:base64(host$es_uuid$kibana_uuid)`.
/// Decodes just enough to build the Elasticsearch base URL.
fn decode_cloud_id(cloud_id: &str) -> Result<String> {
    let encoded = cloud_id
        .split(':')
        .nth(1)
        .ok_or_else(|| anyhow!("malformed cloud_id"))?;
    let decoded = base64::engine::general_purpose::STANDARD.decode(encoded)?;
    let decoded = String::from_utf8(decoded)?;
    let mut parts = decoded.split('$');
    let host = parts.next().ok_or_else(|| anyhow!("malformed cloud_id"))?;
    let es_uuid = parts.next().ok_or_else(|| anyhow!("malformed cloud_id"))?;
    Ok(format!("https://{es_uuid}.{host}"))
}
