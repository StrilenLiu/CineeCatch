use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;

use crate::settings::AppSettings;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomRelayConfig {
    /// "none" | "cloudflare_r2" | "aliyun_oss" | "s3_custom"
    pub provider: String,
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub access_key: String,
    pub secret_key: String,
}

impl CustomRelayConfig {
    pub fn from_settings(s: &AppSettings) -> Option<Self> {
        let provider = s.custom_relay_provider.trim().to_ascii_lowercase();
        if provider.is_empty() || provider == "none" {
            return None;
        }
        let endpoint = s.custom_s3_endpoint.trim().to_string();
        let bucket = s.custom_s3_bucket.trim().to_string();
        let access_key = s.custom_s3_access_key.trim().to_string();
        let secret_key = s.custom_s3_secret_key.trim().to_string();
        if endpoint.is_empty() || bucket.is_empty() || access_key.is_empty() || secret_key.is_empty()
        {
            return None;
        }
        let region = resolve_effective_region(&provider, &endpoint, &s.custom_s3_region);
        Some(Self {
            provider,
            endpoint,
            bucket,
            region,
            access_key,
            secret_key,
        })
    }

    pub fn is_aliyun_oss(&self) -> bool {
        self.provider == "aliyun_oss"
            || self
                .endpoint
                .to_ascii_lowercase()
                .contains(".aliyuncs.com")
    }

    pub fn provider_display_name(&self) -> &'static str {
        let ep = self.endpoint.to_ascii_lowercase();
        if self.is_aliyun_oss() {
            "阿里云 OSS"
        } else if self.provider == "cloudflare_r2" || ep.contains("r2.cloudflarestorage.com") {
            "Cloudflare R2"
        } else if self.provider == "aws_s3" || ep.contains(".amazonaws.com") {
            "AWS S3"
        } else if self.provider == "backblaze_b2" || ep.contains(".backblazeb2.com") {
            "Backblaze B2"
        } else {
            "自定义 S3"
        }
    }
}

/// Auto-infer region when user leaves it blank (e.g. "auto" for R2, "cn-hangzhou" from "oss-cn-hangzhou.aliyuncs.com",
/// "us-east-1" from "s3.us-east-1.amazonaws.com", "us-west-004" from "s3.us-west-004.backblazeb2.com")
pub fn resolve_effective_region(provider: &str, endpoint: &str, raw_region: &str) -> String {
    let trimmed = raw_region.trim();
    if !trimmed.is_empty() {
        // Aliyun OSS V4 region must NOT have "oss-" prefix (e.g. "cn-hangzhou", not "oss-cn-hangzhou")
        if provider == "aliyun_oss" || endpoint.to_ascii_lowercase().contains(".aliyuncs.com") {
            return trimmed
                .strip_prefix("oss-")
                .unwrap_or(trimmed)
                .to_string();
        }
        return trimmed.to_string();
    }
    let host = extract_host_and_scheme(endpoint).1.to_ascii_lowercase();
    if let Some(rest) = host.strip_prefix("oss-") {
        if let Some((reg, _)) = rest.split_once('.') {
            if !reg.is_empty() {
                return reg.to_string();
            }
        }
    }
    if host.contains(".oss-") {
        if let Some((_, after)) = host.split_once(".oss-") {
            if let Some((reg, _)) = after.split_once('.') {
                if !reg.is_empty() {
                    return reg.to_string();
                }
            }
        }
    }
    if let Some(rest) = host.strip_prefix("s3.") {
        if let Some((reg, tail)) = rest.split_once('.') {
            if !reg.is_empty()
                && (tail.contains("amazonaws.com") || tail.contains("backblazeb2.com"))
            {
                return reg.to_string();
            }
        }
    }
    if provider == "aliyun_oss" || host.contains(".aliyuncs.com") {
        "cn-hangzhou".to_string()
    } else if provider == "aws_s3" || host.contains(".amazonaws.com") {
        "us-east-1".to_string()
    } else if provider == "backblaze_b2" || host.contains(".backblazeb2.com") {
        "us-west-004".to_string()
    } else {
        "auto".to_string()
    }
}

fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        let mut kh = Sha256::new();
        kh.update(key);
        let d = kh.finalize();
        key_block[..32].copy_from_slice(&d);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(msg);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    let out = outer.finalize();
    let mut res = [0u8; 32];
    res.copy_from_slice(&out);
    res
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex::encode(h.finalize())
}

/// RFC 3986 strict URI encoding (AWS SigV4 & Aliyun OSS V4 compliant)
fn uri_encode(input: &str, encode_slash: bool) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if unreserved || (!encode_slash && b == b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn extract_host_and_scheme(endpoint: &str) -> (&'static str, String) {
    let t = endpoint.trim().trim_end_matches('/');
    let (scheme, rest) = if let Some(r) = t.strip_prefix("http://") {
        ("http", r)
    } else if let Some(r) = t.strip_prefix("https://") {
        ("https", r)
    } else {
        ("https", t)
    };
    let host = rest.split('/').next().unwrap_or(rest).to_string();
    (scheme, host)
}

/// Compute effective (scheme, host, request_path, canonical_uri) for either:
/// - Aliyun OSS (Virtual-Hosted-Style: `https://<bucket>.<host>/<key>`, CanonicalURI `/<bucket>/<key>`)
/// - Cloudflare R2 / Custom S3 (Path-Style: `https://<host>/<bucket>/<key>`, CanonicalURI `/<bucket>/<key>`)
fn build_target_components(
    cfg: &CustomRelayConfig,
    object_key: &str,
) -> (String, String, String, String) {
    let (scheme, raw_host) = extract_host_and_scheme(&cfg.endpoint);
    let clean_key = object_key.trim_start_matches('/');
    let enc_key = uri_encode(clean_key, false);
    let enc_bucket = uri_encode(cfg.bucket.trim(), true);

    if cfg.is_aliyun_oss() {
        let host_lc = raw_host.to_ascii_lowercase();
        let bucket_prefix = format!("{}.", cfg.bucket.trim().to_ascii_lowercase());
        let host = if host_lc.starts_with(&bucket_prefix) {
            raw_host
        } else {
            format!("{}.{}", cfg.bucket.trim(), raw_host)
        };
        let req_path = format!("/{}", enc_key);
        let canonical_uri = format!("/{}/{}", enc_bucket, enc_key);
        (scheme.to_string(), host, req_path, canonical_uri)
    } else {
        let req_path = format!("/{}/{}", enc_bucket, enc_key);
        let canonical_uri = req_path.clone();
        (scheme.to_string(), raw_host, req_path, canonical_uri)
    }
}

fn sign_aws_v4_key(secret: &str, date_yyyymmdd: &str, region: &str, service: &str) -> [u8; 32] {
    let k_secret = format!("AWS4{}", secret);
    let k_date = hmac_sha256(k_secret.as_bytes(), date_yyyymmdd.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, service.as_bytes());
    hmac_sha256(&k_service, b"aws4_request")
}

fn sign_aliyun_oss_v4_key(secret: &str, date_yyyymmdd: &str, region: &str) -> [u8; 32] {
    let k_secret = format!("aliyun_v4{}", secret);
    let k_date = hmac_sha256(k_secret.as_bytes(), date_yyyymmdd.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"oss");
    hmac_sha256(&k_service, b"aliyun_v4_request")
}

/// Generate a standalone Presigned GET URL (valid `expires_secs`, default 600s) so Receiver can download
/// encrypted pieces directly with ZERO credentials!
pub fn presign_get_url(cfg: &CustomRelayConfig, object_key: &str, expires_secs: u64) -> String {
    let now = Utc::now();
    let date_stamp = now.format("%Y%m%d").to_string();
    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    presign_get_url_at(cfg, object_key, expires_secs, &date_stamp, &amz_date)
}

pub fn presign_get_url_at(
    cfg: &CustomRelayConfig,
    object_key: &str,
    expires_secs: u64,
    date_stamp: &str,
    iso_date: &str,
) -> String {
    let (scheme, host, req_path, canonical_uri) = build_target_components(cfg, object_key);
    let exp_str = expires_secs.clamp(60, 3600).to_string();

    if cfg.is_aliyun_oss() {
        let scope = format!("{}/{}/oss/aliyun_v4_request", date_stamp, cfg.region);
        let cred = format!("{}/{}", cfg.access_key, scope);
        // Must be strictly sorted alphabetically by key!
        let mut params = vec![
            ("x-oss-additional-headers", "host".to_string()),
            ("x-oss-credential", cred),
            ("x-oss-date", iso_date.to_string()),
            ("x-oss-expires", exp_str),
            ("x-oss-signature-version", "OSS4-HMAC-SHA256".to_string()),
        ];
        params.sort_by(|a, b| a.0.cmp(b.0));

        let canonical_qs = params
            .iter()
            .map(|(k, v)| format!("{}={}", uri_encode(k, true), uri_encode(v, true)))
            .collect::<Vec<_>>()
            .join("&");

        let canonical_headers = format!("host:{}\n", host);
        let additional_headers = "host";
        let canonical_req = format!(
            "GET\n{}\n{}\n{}\n{}\nUNSIGNED-PAYLOAD",
            canonical_uri, canonical_qs, canonical_headers, additional_headers
        );
        let string_to_sign = format!(
            "OSS4-HMAC-SHA256\n{}\n{}\n{}",
            iso_date,
            scope,
            sha256_hex(canonical_req.as_bytes())
        );
        let signing_key = sign_aliyun_oss_v4_key(&cfg.secret_key, date_stamp, &cfg.region);
        let sig = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes()));

        format!(
            "{}://{}{}?{}&x-oss-signature={}",
            scheme, host, req_path, canonical_qs, sig
        )
    } else {
        let scope = format!("{}/{}/s3/aws4_request", date_stamp, cfg.region);
        let cred = format!("{}/{}", cfg.access_key, scope);
        let mut params = vec![
            ("X-Amz-Algorithm", "AWS4-HMAC-SHA256".to_string()),
            ("X-Amz-Credential", cred),
            ("X-Amz-Date", iso_date.to_string()),
            ("X-Amz-Expires", exp_str),
            ("X-Amz-SignedHeaders", "host".to_string()),
        ];
        params.sort_by(|a, b| a.0.cmp(b.0));

        let canonical_qs = params
            .iter()
            .map(|(k, v)| format!("{}={}", uri_encode(k, true), uri_encode(v, true)))
            .collect::<Vec<_>>()
            .join("&");

        let canonical_headers = format!("host:{}\n", host);
        let canonical_req = format!(
            "GET\n{}\n{}\n{}\nhost\nUNSIGNED-PAYLOAD",
            canonical_uri, canonical_qs, canonical_headers
        );
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{}\n{}\n{}",
            iso_date,
            scope,
            sha256_hex(canonical_req.as_bytes())
        );
        let signing_key = sign_aws_v4_key(&cfg.secret_key, date_stamp, &cfg.region, "s3");
        let sig = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes()));

        format!(
            "{}://{}{}?{}&X-Amz-Signature={}",
            scheme, host, req_path, canonical_qs, sig
        )
    }
}

/// Upload an encrypted piece (`PUT`) to user's Cloudflare R2 / Aliyun OSS / S3 bucket and return a
/// 10-minute Presigned GET URL for the receiver.
pub async fn put_encrypted_piece(
    client: &reqwest::Client,
    cfg: &CustomRelayConfig,
    object_key: &str,
    data: Vec<u8>,
) -> Result<String, String> {
    let now = Utc::now();
    let date_stamp = now.format("%Y%m%d").to_string();
    let iso_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let (scheme, host, req_path, canonical_uri) = build_target_components(cfg, object_key);
    let url = format!("{}://{}{}", scheme, host, req_path);
    let content_type = "application/octet-stream";

    let resp = if cfg.is_aliyun_oss() {
        let scope = format!("{}/{}/oss/aliyun_v4_request", date_stamp, cfg.region);
        // Aliyun OSS V4: mandatory headers (content-type, x-oss-*) + AdditionalHeaders (host)
        let canonical_headers = format!(
            "content-type:{}\nhost:{}\nx-oss-content-sha256:UNSIGNED-PAYLOAD\nx-oss-date:{}\n",
            content_type, host, iso_date
        );
        let additional_headers = "host";
        let canonical_req = format!(
            "PUT\n{}\n\n{}\n{}\nUNSIGNED-PAYLOAD",
            canonical_uri, canonical_headers, additional_headers
        );
        let string_to_sign = format!(
            "OSS4-HMAC-SHA256\n{}\n{}\n{}",
            iso_date,
            scope,
            sha256_hex(canonical_req.as_bytes())
        );
        let signing_key = sign_aliyun_oss_v4_key(&cfg.secret_key, &date_stamp, &cfg.region);
        let sig = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes()));
        let auth = format!(
            "OSS4-HMAC-SHA256 Credential={}/{},AdditionalHeaders={},Signature={}",
            cfg.access_key, scope, additional_headers, sig
        );

        client
            .put(&url)
            .header("Host", &host)
            .header("Content-Type", content_type)
            .header("x-oss-date", &iso_date)
            .header("x-oss-content-sha256", "UNSIGNED-PAYLOAD")
            .header("Authorization", auth)
            .body(data)
            .send()
            .await
            .map_err(|e| format!("{} 上传连接失败: {}", cfg.provider_display_name(), e))?
    } else {
        let payload_hash = sha256_hex(&data);
        let scope = format!("{}/{}/s3/aws4_request", date_stamp, cfg.region);
        let canonical_headers = format!(
            "content-type:{}\nhost:{}\nx-amz-content-sha256:{}\nx-amz-date:{}\n",
            content_type, host, payload_hash, iso_date
        );
        let signed_headers = "content-type;host;x-amz-content-sha256;x-amz-date";
        let canonical_req = format!(
            "PUT\n{}\n\n{}\n{}\n{}",
            canonical_uri, canonical_headers, signed_headers, payload_hash
        );
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{}\n{}\n{}",
            iso_date,
            scope,
            sha256_hex(canonical_req.as_bytes())
        );
        let signing_key = sign_aws_v4_key(&cfg.secret_key, &date_stamp, &cfg.region, "s3");
        let sig = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes()));
        let auth = format!(
            "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
            cfg.access_key, scope, signed_headers, sig
        );

        client
            .put(&url)
            .header("Host", &host)
            .header("Content-Type", content_type)
            .header("x-amz-date", &iso_date)
            .header("x-amz-content-sha256", &payload_hash)
            .header("Authorization", auth)
            .body(data)
            .send()
            .await
            .map_err(|e| format!("{} 上传连接失败: {}", cfg.provider_display_name(), e))?
    };

    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        let body_snippet = resp.text().await.unwrap_or_default();
        let brief: String = body_snippet.chars().take(180).collect();
        return Err(format!(
            "{} 上传失败 (HTTP {}): {}",
            cfg.provider_display_name(),
            code,
            brief.trim()
        ));
    }

    Ok(presign_get_url(cfg, object_key, 600))
}

/// Immediately delete a temporary encrypted piece from the user's R2/OSS bucket so zero residue remains!
pub async fn delete_object(
    client: &reqwest::Client,
    cfg: &CustomRelayConfig,
    object_key: &str,
) -> Result<(), String> {
    let now = Utc::now();
    let date_stamp = now.format("%Y%m%d").to_string();
    let iso_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let (scheme, host, req_path, canonical_uri) = build_target_components(cfg, object_key);
    let url = format!("{}://{}{}", scheme, host, req_path);

    let resp = if cfg.is_aliyun_oss() {
        let scope = format!("{}/{}/oss/aliyun_v4_request", date_stamp, cfg.region);
        let canonical_headers = format!(
            "host:{}\nx-oss-content-sha256:UNSIGNED-PAYLOAD\nx-oss-date:{}\n",
            host, iso_date
        );
        let additional_headers = "host";
        let canonical_req = format!(
            "DELETE\n{}\n\n{}\n{}\nUNSIGNED-PAYLOAD",
            canonical_uri, canonical_headers, additional_headers
        );
        let string_to_sign = format!(
            "OSS4-HMAC-SHA256\n{}\n{}\n{}",
            iso_date,
            scope,
            sha256_hex(canonical_req.as_bytes())
        );
        let signing_key = sign_aliyun_oss_v4_key(&cfg.secret_key, &date_stamp, &cfg.region);
        let sig = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes()));
        let auth = format!(
            "OSS4-HMAC-SHA256 Credential={}/{},AdditionalHeaders={},Signature={}",
            cfg.access_key, scope, additional_headers, sig
        );

        client
            .delete(&url)
            .header("Host", &host)
            .header("x-oss-date", &iso_date)
            .header("x-oss-content-sha256", "UNSIGNED-PAYLOAD")
            .header("Authorization", auth)
            .send()
            .await
            .map_err(|e| format!("{} 删除失败: {}", cfg.provider_display_name(), e))?
    } else {
        let empty_hash = sha256_hex(b"");
        let scope = format!("{}/{}/s3/aws4_request", date_stamp, cfg.region);
        let canonical_headers = format!(
            "host:{}\nx-amz-content-sha256:{}\nx-amz-date:{}\n",
            host, empty_hash, iso_date
        );
        let signed_headers = "host;x-amz-content-sha256;x-amz-date";
        let canonical_req = format!(
            "DELETE\n{}\n\n{}\n{}\n{}",
            canonical_uri, canonical_headers, signed_headers, empty_hash
        );
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{}\n{}\n{}",
            iso_date,
            scope,
            sha256_hex(canonical_req.as_bytes())
        );
        let signing_key = sign_aws_v4_key(&cfg.secret_key, &date_stamp, &cfg.region, "s3");
        let sig = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes()));
        let auth = format!(
            "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
            cfg.access_key, scope, signed_headers, sig
        );

        client
            .delete(&url)
            .header("Host", &host)
            .header("x-amz-date", &iso_date)
            .header("x-amz-content-sha256", &empty_hash)
            .header("Authorization", auth)
            .send()
            .await
            .map_err(|e| format!("{} 删除失败: {}", cfg.provider_display_name(), e))?
    };

    if resp.status().is_success() || resp.status().as_u16() == 404 {
        Ok(())
    } else {
        Err(format!(
            "{} 删除返回 HTTP {}",
            cfg.provider_display_name(),
            resp.status().as_u16()
        ))
    }
}

/// Live end-to-end self-test for SettingsModal "测试连接":
/// Performs PUT -> Presigned GET (byte-exact verify) -> DELETE of a 32-byte probe object!
#[tauri::command]
pub async fn cloud_test_custom_relay(
    provider: String,
    endpoint: String,
    bucket: String,
    region: String,
    access_key: String,
    secret_key: String,
) -> Result<String, String> {
    let ep = endpoint.trim().to_string();
    let bk = bucket.trim().to_string();
    let ak = access_key.trim().to_string();
    let sk = secret_key.trim().to_string();
    if ep.is_empty() || bk.is_empty() || ak.is_empty() || sk.is_empty() {
        return Err("请完整填写 Endpoint、Bucket、AccessKey ID 与 Secret Access Key".to_string());
    }
    let effective_region = resolve_effective_region(&provider, &ep, &region);
    let cfg = CustomRelayConfig {
        provider: provider.trim().to_ascii_lowercase(),
        endpoint: ep,
        bucket: bk,
        region: effective_region.clone(),
        access_key: ak,
        secret_key: sk,
    };

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .connect_timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {}", e))?;

    let probe_key = format!("cineecatch-tmp/probe-{}.bin", uuid::Uuid::new_v4());
    let probe_data = b"CineeCatch-S3-Relay-Verify-OK!".to_vec();

    let presigned_url = put_encrypted_piece(&client, &cfg, &probe_key, probe_data.clone()).await?;

    let dl_resp = client
        .get(&presigned_url)
        .send()
        .await
        .map_err(|e| format!("{} 预签名下载验证失败: {}", cfg.provider_display_name(), e))?;
    if !dl_resp.status().is_success() {
        let _ = delete_object(&client, &cfg, &probe_key).await;
        return Err(format!(
            "{} 预签名下载返回 HTTP {}",
            cfg.provider_display_name(),
            dl_resp.status().as_u16()
        ));
    }
    let dl_bytes = dl_resp
        .bytes()
        .await
        .map_err(|e| format!("读取验证数据失败: {}", e))?;

    let _ = delete_object(&client, &cfg, &probe_key).await;

    if dl_bytes.as_ref() != probe_data.as_slice() {
        return Err("上传与预签名下载校验内容不一致".to_string());
    }

    Ok(format!(
        "{} 连接测试成功（上传 + 预签名直链下载 + 自动清理全部通过 · 区域 {}）",
        cfg.provider_display_name(),
        effective_region
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cloudflare_r2_sigv4_presigned_url() {
        let cfg = CustomRelayConfig {
            provider: "cloudflare_r2".to_string(),
            endpoint: "https://abc123.r2.cloudflarestorage.com".to_string(),
            bucket: "cineecatch-relay".to_string(),
            region: "auto".to_string(),
            access_key: "AKTEST123".to_string(),
            secret_key: "SKSECRET456".to_string(),
        };
        assert!(!cfg.is_aliyun_oss());
        let url = presign_get_url_at(&cfg, "tmp/p0.ccenc", 600, "20261228", "20261228T120000Z");
        assert!(url.starts_with(
            "https://abc123.r2.cloudflarestorage.com/cineecatch-relay/tmp/p0.ccenc?"
        ));
        assert!(url.contains("X-Amz-Algorithm=AWS4-HMAC-SHA256"));
        assert!(url.contains("X-Amz-Expires=600"));
        assert!(url.contains("X-Amz-SignedHeaders=host"));
        assert!(url.contains("&X-Amz-Signature="));
    }

    #[test]
    fn test_aliyun_oss_v4_virtual_host_and_region_inference() {
        let reg = resolve_effective_region("aliyun_oss", "https://oss-cn-hangzhou.aliyuncs.com", "");
        assert_eq!(reg, "cn-hangzhou");
        let reg2 = resolve_effective_region("aliyun_oss", "oss-cn-shanghai.aliyuncs.com", "oss-cn-beijing");
        assert_eq!(reg2, "cn-beijing");

        let cfg = CustomRelayConfig {
            provider: "aliyun_oss".to_string(),
            endpoint: "https://oss-cn-hangzhou.aliyuncs.com".to_string(),
            bucket: "my-cc-bucket".to_string(),
            region: reg,
            access_key: "LTAI5tTest".to_string(),
            secret_key: "SecretOssKey".to_string(),
        };
        assert!(cfg.is_aliyun_oss());
        let url = presign_get_url_at(&cfg, "tmp/piece_0.bin", 600, "20261228", "20261228T120000Z");
        assert!(url.starts_with("https://my-cc-bucket.oss-cn-hangzhou.aliyuncs.com/tmp/piece_0.bin?"));
        assert!(url.contains("x-oss-signature-version=OSS4-HMAC-SHA256"));
        assert!(url.contains("x-oss-additional-headers=host"));
        assert!(url.contains("x-oss-expires=600"));
        assert!(url.contains("&x-oss-signature="));
    }
}
