//! Read the explicitly configured compatible gateway's model IDs, never model inference.
use super::ProviderProfile;
use serde_json::{json, Value};
use std::{collections::BTreeMap, time::Duration};

pub(super) fn query(profile: &ProviderProfile) -> Result<Vec<Value>, String> {
    let endpoint = profile.endpoint.as_deref().ok_or("未配置网关地址")?;
    let key = profile
        .api_key()
        .filter(|k| !k.is_empty())
        .ok_or("未配置网关密钥")?;
    super::role_environment("codex", profile, None).map_err(|_| "网关配置无效")?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "无法准备模型目录查询")?
        .block_on(async {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(8))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|_| "无法准备模型目录查询")?;
            let mut response = client
                .get(format!("{}/models", endpoint.trim_end_matches('/')))
                .bearer_auth(key)
                .send()
                .await
                .map_err(|_| "无法连接模型目录，请检查网关网络")?;
            if !response.status().is_success() {
                return Err(format!(
                    "网关模型目录返回 HTTP {}",
                    response.status().as_u16()
                ));
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|_| "模型目录读取失败")?
            {
                if bytes.len() + chunk.len() > 2 * 1024 * 1024 {
                    return Err("模型目录超过 2 MiB".into());
                }
                bytes.extend_from_slice(&chunk);
            }
            let value: Value =
                serde_json::from_slice(&bytes).map_err(|_| "网关模型目录不是有效 JSON")?;
            let data = value["data"]
                .as_array()
                .ok_or("网关模型目录缺少 data 列表")?;
            let mut rows = BTreeMap::new();
            for row in data.iter().take(5000) {
                if let Some(id) = row["id"].as_str().filter(|id| {
                    !id.is_empty() && id.len() <= 200 && !id.chars().any(char::is_control)
                }) {
                    let mut model=json!({"id":id,"display_name":row["display_name"].as_str().unwrap_or(id).chars().take(200).collect::<String>()});
                    model.as_object_mut().unwrap().extend(super::model_capabilities(row));
                    rows.insert(id.to_owned(),model);
                }
            }
            Ok(rows.into_values().collect())
        })
}
