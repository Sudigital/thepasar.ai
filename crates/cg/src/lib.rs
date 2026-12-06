//! Typed Coingecko Pro client.
//!
//! Only the endpoints the desk needs: token info (security + holders),
//! top holders, pools, and news. The client is intentionally thin; the
//! evidence composition lives in `build_evidence`, which is pure and tested.

use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use evidence::{Authority, Evidence, NewsItem};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;

const DEFAULT_BASE: &str = "https://pro-api.coingecko.com/api/v3";

#[derive(Debug, Clone, Deserialize)]
struct Envelope<T> {
    data: T,
}

#[derive(Debug, Clone, Deserialize)]
struct TokenInfoData {
    attributes: TokenInfo,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct TokenInfo {
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub symbol: String,
    #[serde(default)]
    pub decimals: u8,
    #[serde(default)]
    pub holders: Option<Holders>,
    #[serde(default)]
    pub mint_authority: String,
    #[serde(default)]
    pub freeze_authority: String,
    #[serde(default)]
    pub is_honeypot: Value,
    #[serde(default)]
    pub gt_score: f64,
    #[serde(default)]
    pub developer_holding_percentage: String,
    #[serde(default)]
    pub coingecko_coin_id: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Holders {
    #[serde(default)]
    pub count: u64,
    #[serde(default)]
    pub distribution_percentage: Distribution,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Distribution {
    #[serde(default)]
    pub top_10: String,
}

#[derive(Debug, Clone, Deserialize)]
struct PoolsEnvelope {
    data: Vec<PoolWrap>,
}

#[derive(Debug, Clone, Deserialize)]
struct PoolWrap {
    attributes: Pool,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Pool {
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub base_token_price_usd: String,
    #[serde(default)]
    pub reserve_in_usd: String,
    #[serde(default)]
    pub volume_usd: VolumeUsd,
    #[serde(default)]
    pub price_change_percentage: Value,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct VolumeUsd {
    #[serde(default)]
    pub h24: String,
}

#[derive(Debug, Clone, Deserialize)]
struct HoldersEnvelope {
    data: HoldersData,
}

#[derive(Debug, Clone, Deserialize)]
struct HoldersData {
    attributes: HoldersAttrs,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct HoldersAttrs {
    #[serde(default)]
    pub holders: Vec<Holder>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Holder {
    #[serde(default)]
    pub percentage: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct NewsRaw {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub source_name: String,
    #[serde(default)]
    pub posted_at: String,
    #[serde(default)]
    pub related_coin_ids: Vec<String>,
}

pub struct Client {
    http: reqwest::Client,
    base: String,
    key: String,
}

impl Client {
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::new(),
            base: DEFAULT_BASE.to_string(),
            key: key.into(),
        }
    }

    pub fn with_base(mut self, base: impl Into<String>) -> Self {
        self.base = base.into();
        self
    }

    async fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, String)]) -> Result<T> {
        let url = format!(
            "{}/{}",
            self.base.trim_end_matches('/'),
            path.trim_start_matches('/')
        );
        let mut req = self
            .http
            .get(&url)
            .header("x-cg-pro-api-key", &self.key)
            .header("accept", "application/json");
        if !query.is_empty() {
            req = req.query(query);
        }
        let res = req.send().await?;
        let status = res.status();
        let text = res.text().await?;
        if !status.is_success() {
            anyhow::bail!("coingecko {url} -> {status}: {text}");
        }
        Ok(serde_json::from_str(&text)?)
    }

    pub async fn token_info(&self, address: &str) -> Result<TokenInfo> {
        let env: Envelope<TokenInfoData> = self
            .get(
                &format!("onchain/networks/solana/tokens/{address}/info"),
                &[],
            )
            .await?;
        Ok(env.data.attributes)
    }

    pub async fn top_holders(&self, address: &str) -> Result<HoldersAttrs> {
        let env: HoldersEnvelope = self
            .get(
                &format!("onchain/networks/solana/tokens/{address}/top_holders"),
                &[],
            )
            .await?;
        Ok(env.data.attributes)
    }

    pub async fn pools(&self, address: &str) -> Result<Vec<Pool>> {
        let env: PoolsEnvelope = self
            .get(
                &format!("onchain/networks/solana/tokens/{address}/pools"),
                &[],
            )
            .await?;
        Ok(env.data.into_iter().map(|w| w.attributes).collect())
    }

    pub async fn news(&self) -> Result<Vec<NewsRaw>> {
        self.get("news", &[]).await
    }

    /// Fetch and compose one grounded evidence snapshot.
    pub async fn evidence(&self, address: &str) -> Result<Evidence> {
        validate_token_address(address)?;
        let info = self.token_info(address).await?;
        let pools = self.pools(address).await?;
        let holders = self
            .top_holders(address)
            .await
            .map(|h| h.holders)
            .unwrap_or_default();
        let all_news = self.news().await.unwrap_or_default();
        let mut filtered: Vec<NewsRaw> = all_news
            .iter()
            .filter(|n| {
                !info.coingecko_coin_id.is_empty()
                    && n.related_coin_ids
                        .iter()
                        .any(|id| id == &info.coingecko_coin_id)
            })
            .cloned()
            .collect();
        if filtered.is_empty() {
            filtered = all_news.into_iter().take(3).collect();
        }
        Ok(build_evidence(
            &info,
            &pools,
            &holders,
            &filtered,
            Utc::now().to_rfc3339(),
        ))
    }
}

fn parse_f64(s: &str) -> f64 {
    s.parse::<f64>().unwrap_or(0.0)
}

fn parse_number(s: &str) -> Option<f64> {
    let value: f64 = s.trim().parse().ok()?;
    value.is_finite().then_some(value)
}

/// `"no"` is an explicit revocation; `"unknown"` and an empty field are not.
fn authority(s: &str) -> Authority {
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("unknown") {
        Authority::Unknown
    } else if s.eq_ignore_ascii_case("no")
        || s.eq_ignore_ascii_case("null")
        || s.eq_ignore_ascii_case("none")
    {
        Authority::Revoked
    } else {
        Authority::Live(s.to_string())
    }
}

/// Only an explicit boolean answer is a classification; `"unknown"` is `None`.
fn honeypot(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(flag) => Some(*flag),
        Value::String(s) if s.eq_ignore_ascii_case("true") => Some(true),
        Value::String(s) if s.eq_ignore_ascii_case("false") => Some(false),
        _ => None,
    }
}

/// A Solana address is base58 of exactly 32 bytes. The address is a URL path
/// segment upstream, so it is validated before any request is built.
pub fn validate_token_address(address: &str) -> Result<()> {
    let raw = bs58::decode(address)
        .into_vec()
        .map_err(|_| anyhow!("token address is not base58"))?;
    if raw.len() != 32 {
        bail!("token address must decode to 32 bytes, got {}", raw.len());
    }
    Ok(())
}

fn pool_change_24h(p: &Pool) -> f64 {
    p.price_change_percentage
        .get("h24")
        .and_then(|v| v.as_str())
        .map(parse_f64)
        .unwrap_or(0.0)
}

/// Pure composition: every field is copied from a Coingecko response.
///
/// `price_usd` uses the deepest pool's `base_token_price_usd`; the token is
/// the base side of its top pool. A pool where it is the quote side would
/// report the other token's price, so the top pool is the honest choice.
pub fn build_evidence(
    info: &TokenInfo,
    pools: &[Pool],
    holders: &[Holder],
    news: &[NewsRaw],
    fetched_at: String,
) -> Evidence {
    let mut sorted: Vec<&Pool> = pools.iter().collect();
    sorted.sort_by(|a, b| {
        parse_f64(&b.reserve_in_usd)
            .partial_cmp(&parse_f64(&a.reserve_in_usd))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let top: Vec<&Pool> = sorted.into_iter().take(3).collect();
    let liquidity_usd: f64 = top.iter().map(|p| parse_f64(&p.reserve_in_usd)).sum();
    let volume_24h_usd: f64 = top.iter().map(|p| parse_f64(&p.volume_usd.h24)).sum();
    let price_usd = top
        .first()
        .map(|p| parse_f64(&p.base_token_price_usd))
        .unwrap_or(0.0);
    let price_change_24h_pct = top.first().map(|p| pool_change_24h(p)).unwrap_or(0.0);
    let top10_holder_pct = info
        .holders
        .as_ref()
        .and_then(|h| parse_number(&h.distribution_percentage.top_10))
        .filter(|v| *v > 0.0)
        .or_else(|| {
            let sum: f64 = holders
                .iter()
                .filter_map(|h| parse_number(&h.percentage))
                .sum();
            (sum > 0.0).then_some(sum)
        });
    let holders_count = info.holders.as_ref().map(|h| h.count);

    Evidence {
        token: info.address.clone(),
        symbol: info.symbol.clone(),
        name: info.name.clone(),
        price_usd,
        liquidity_usd,
        volume_24h_usd,
        price_change_24h_pct,
        top10_holder_pct,
        holders: holders_count,
        mint_authority: authority(&info.mint_authority),
        freeze_authority: authority(&info.freeze_authority),
        is_honeypot: honeypot(&info.is_honeypot),
        gt_score: info.gt_score,
        news: news
            .iter()
            .take(3)
            .map(|n| NewsItem {
                title: n.title.clone(),
                url: n.url.clone(),
                source: n.source_name.clone(),
                posted_at: n.posted_at.clone(),
            })
            .collect(),
        fetched_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> TokenInfo {
        serde_json::from_str(
            r#"{
              "address":"DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263",
              "name":"Bonk","symbol":"Bonk","decimals":5,
              "holders":{"count":1015142,"distribution_percentage":{"top_10":"40.779"}},
              "mint_authority":"no","freeze_authority":"no",
              "is_honeypot":"unknown","gt_score":59.5,
              "developer_holding_percentage":"0.0","coingecko_coin_id":"bonk"
            }"#,
        )
        .unwrap()
    }

    fn pools() -> Vec<Pool> {
        serde_json::from_str(
            r#"[
              {"address":"p1","name":"Bonk / SOL","base_token_price_usd":"0.000001728","reserve_in_usd":"100000","volume_usd":{"h24":"5000"},"price_change_percentage":{"h24":"2.5"}},
              {"address":"p2","name":"Bonk / USDC","base_token_price_usd":"0.000001720","reserve_in_usd":"50000","volume_usd":{"h24":"1500"},"price_change_percentage":{"h24":"1.0"}},
              {"address":"p3","name":"Bonk / XYZ","base_token_price_usd":"0.000001700","reserve_in_usd":"25000","volume_usd":{"h24":"500"},"price_change_percentage":{"h24":"-3.0"}},
              {"address":"p4","name":"Bonk / dust","base_token_price_usd":"1","reserve_in_usd":"1","volume_usd":{"h24":"0"},"price_change_percentage":{"h24":"99"}}
            ]"#,
        )
        .unwrap()
    }

    fn holders() -> Vec<Holder> {
        serde_json::from_str(r#"[{"percentage":"10.1"},{"percentage":"9.5"}]"#).unwrap()
    }

    fn news() -> Vec<NewsRaw> {
        serde_json::from_str(
            r#"[{"title":"Bonk rallies","url":"https://example.com/b","source_name":"Example","posted_at":"2026-12-05T11:00:00Z","related_coin_ids":["bonk"]}]"#,
        )
        .unwrap()
    }

    fn evidence() -> Evidence {
        build_evidence(&info(), &pools(), &holders(), &news(), "now".into())
    }

    #[test]
    fn composes_only_the_top_three_pools() {
        let e = evidence();
        assert_eq!(e.liquidity_usd, 175_000.0);
        assert_eq!(e.volume_24h_usd, 7_000.0);
        assert!((e.price_change_24h_pct - 2.5).abs() < 1e-9);
        assert!((e.price_usd - 0.000001728).abs() < 1e-15);
        assert_eq!(e.top10_holder_pct, Some(40.779));
        assert_eq!(e.holders, Some(1_015_142));
    }

    #[test]
    fn copies_security_fields() {
        let mut i = info();
        i.mint_authority = "Auth111".into();
        i.freeze_authority = "no".into();
        i.is_honeypot = serde_json::json!(true);
        let e = build_evidence(&i, &pools(), &holders(), &news(), "now".into());
        assert_eq!(e.mint_authority, Authority::Live("Auth111".into()));
        assert_eq!(e.freeze_authority, Authority::Revoked);
        assert_eq!(e.is_honeypot, Some(true));
    }

    #[test]
    fn unknown_honeypot_is_not_a_clear_verdict() {
        assert_eq!(honeypot(&serde_json::json!("unknown")), None);
        assert_eq!(honeypot(&serde_json::json!(null)), None);
        assert_eq!(honeypot(&serde_json::json!("TRUE")), Some(true));
        assert_eq!(honeypot(&serde_json::json!(false)), Some(false));
        assert_eq!(evidence().is_honeypot, None);
    }

    #[test]
    fn unknown_authority_is_not_a_revocation() {
        assert_eq!(authority(""), Authority::Unknown);
        assert_eq!(authority("unknown"), Authority::Unknown);
        assert_eq!(authority("  no "), Authority::Revoked);
        assert_eq!(authority("null"), Authority::Revoked);
        assert_eq!(authority("Freeze111"), Authority::Live("Freeze111".into()));
    }

    #[test]
    fn falls_back_to_holder_sum() {
        let mut i = info();
        i.holders = None;
        let e = build_evidence(&i, &pools(), &holders(), &news(), "now".into());
        assert_eq!(e.top10_holder_pct, Some(19.6));
        assert_eq!(e.holders, None);
    }

    #[test]
    fn missing_holder_data_stays_missing() {
        let mut i = info();
        i.holders = None;
        let e = build_evidence(&i, &pools(), &[], &news(), "now".into());
        assert_eq!(e.top10_holder_pct, None);
    }

    #[test]
    fn evidence_hash_is_stable() {
        assert_eq!(evidence().hash(), evidence().hash());
    }

    #[test]
    fn validates_base58_32_byte_addresses() {
        validate_token_address("DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263").unwrap();
        // "So11111111111111111111111111111111111111112" is 32 bytes.
        validate_token_address("So11111111111111111111111111111111111111112").unwrap();
        assert!(validate_token_address("").is_err());
        assert!(validate_token_address("0OIl").is_err());
        assert!(validate_token_address("1111111111111111111111111111111").is_err()); // 31 bytes
        assert!(validate_token_address("111111111111111111111111111111111").is_err()); // 33 bytes
        assert!(
            validate_token_address("DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263/info").is_err()
        );
    }
}
