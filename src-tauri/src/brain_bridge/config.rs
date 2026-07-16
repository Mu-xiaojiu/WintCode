//! brain_bridge 非敏感配置持久化（baseUrl/model/provider，**绝不含 apiKey**）。
//!
//! 密钥走 `credentials.rs` 的系统安全存储（Windows Credential Manager），两者物理上是
//! 完全不同的存储介质——即使这份 JSON 配置文件被意外泄露（比如打进备份、误传给他人），
//! 也不可能带出密钥，因为 `BrainConfig` 这个类型本身就没有 apiKey 字段（见 sidecar.rs）。
//!
//! 落盘位置：`%APPDATA%\aihelper\brain-config.json`。**项目当前仅覆盖 Windows**
//! （见 `docs/architecture.md` 的技术栈选型），故不为了跨平台引入额外的目录解析依赖
//! （如 `dirs` crate）——若后续要支持 macOS/Linux，需要在这里补上对应平台的标准配置
//! 目录解析，`load`/`save` 的签名本身不需要变。

use crate::brain_bridge::BrainConfig;
use std::path::PathBuf;

/// 落盘 schema——刻意与 `BrainConfig` 分开定义（即使字段目前一致），这样未来
/// `BrainConfig` 加了内部专用字段（比如运行时缓存），不会被这里的 `#[derive(Serialize)]`
/// 意外带下去；落盘写什么，由这个类型显式收敛控制。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct PersistedConfig {
    base_url: String,
    model: String,
    provider: String,
}

fn config_file_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(appdata).join("aihelper").join("brain-config.json"))
}

/// 读取已保存的配置。文件不存在 / 内容损坏 / `APPDATA` 未设置都返回 `None`——
/// 这些都是合法场景（首次运行、用户手动删了文件），调用方应回落到环境变量/默认值，
/// 不是硬错误，不应该阻止应用启动。
pub fn load() -> Option<BrainConfig> {
    let path = config_file_path()?;
    let content = std::fs::read_to_string(&path).ok()?;
    let parsed: PersistedConfig = serde_json::from_str(&content).ok()?;
    Some(BrainConfig {
        base_url: parsed.base_url,
        model: parsed.model,
        provider: parsed.provider,
    })
}

/// 保存配置（覆盖写整份文件）。**类型签名本身就防止误写密钥**——`BrainConfig` 没有
/// apiKey 字段，调用方不可能不小心把密钥传进来落盘。
pub fn save(config: &BrainConfig) -> std::io::Result<()> {
    let path = config_file_path().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "APPDATA environment variable not set, cannot resolve config file path",
        )
    })?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let persisted = PersistedConfig {
        base_url: config.base_url.clone(),
        model: config.model.clone(),
        provider: config.provider.clone(),
    };
    let json = serde_json::to_string_pretty(&persisted)?;
    std::fs::write(path, json)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 验证序列化/反序列化往返本身（不碰真实文件系统，纯内存层面验证 schema 正确）。
    #[test]
    fn persisted_config_roundtrips_through_json() {
        let original = PersistedConfig {
            base_url: "http://127.0.0.1:4001/v1".to_string(),
            model: "test-model".to_string(),
            provider: "openai-compatible".to_string(),
        };
        let json = serde_json::to_string(&original).unwrap();
        let parsed: PersistedConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.base_url, original.base_url);
        assert_eq!(parsed.model, original.model);
        assert_eq!(parsed.provider, original.provider);
    }

    /// 验证 `PersistedConfig` 序列化后的 JSON 字段名，确保没有意外带出 `BrainConfig`
    /// 可能存在的其它字段（防止未来给 BrainConfig 加字段时，这里 derive 出的
    /// Serialize 悄悄多序列化了什么）。
    #[test]
    fn persisted_config_json_has_exactly_three_fields() {
        let cfg = PersistedConfig {
            base_url: "x".to_string(),
            model: "y".to_string(),
            provider: "z".to_string(),
        };
        let value: serde_json::Value = serde_json::to_value(&cfg).unwrap();
        let obj = value.as_object().unwrap();
        assert_eq!(obj.len(), 3, "expected exactly 3 fields, got: {obj:?}");
        assert!(obj.contains_key("base_url"));
        assert!(obj.contains_key("model"));
        assert!(obj.contains_key("provider"));
        assert!(
            !obj.contains_key("apiKey") && !obj.contains_key("api_key"),
            "PersistedConfig must never contain an api key field"
        );
    }

    // 真实读写 %APPDATA% 文件系统的往返测试标 #[ignore]（不适合无人值守 CI 默认跑，
    // 且会在开发者本机留下一个真实文件——手动验证即可）。
    #[test]
    #[ignore]
    fn load_save_roundtrip_on_real_filesystem() {
        let cfg = BrainConfig {
            base_url: "http://127.0.0.1:9999/v1".to_string(),
            model: "roundtrip-test-model".to_string(),
            provider: "openai-compatible".to_string(),
        };
        save(&cfg).expect("save should succeed");
        let loaded = load().expect("load should find the file we just saved");
        assert_eq!(loaded.base_url, cfg.base_url);
        assert_eq!(loaded.model, cfg.model);
        assert_eq!(loaded.provider, cfg.provider);
    }
}
