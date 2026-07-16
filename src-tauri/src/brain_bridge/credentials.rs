//! brain_bridge 密钥安全存储（design.md 「四、」候选A，已用 `examples/keyring_spike.rs`
//! 实测验证 `keyring` crate 在本机 Windows（Credential Manager 后端）可用）。
//!
//! ## 安全边界（硬约束，对应 design.md 四、1）
//! 设置面板提交密钥后，Rust 命令**接住这一次明文**，但：
//!   - **不写日志**：任何经过本模块的密钥值都不打印、不 `tracing::info!` 带出去。
//!   - **不写配置文件明文**：非敏感配置（baseUrl/model/provider）走 `config.rs` 的 JSON
//!     文件持久化，密钥**绝不**进那份文件。
//!   - **立即转存系统安全存储**：`set_api_key` 写入后，调用方应尽快让持有的 `String`
//!     离开作用域（Rust 的 drop 会清理栈上/堆上的内存，但不做内存置零——`zeroize` 不在
//!     本次 MVP 范围，标记为已知限制，见下方「已知限制」）。
//!   - **spawn 前读一次，读完即用即弃**：`get_api_key` 只在 `sidecar::spawn_gateway`
//!     即将拼子进程 env 时调用一次，取到的 `String` 只活在那个函数调用栈里。
//!
//! ## 已知限制（MVP 范围内接受，未来可加固）
//! - 读出的 `String` 没有用 `zeroize` 等 crate 做内存置零处理——密钥在被使用完后，
//!   底层内存不保证被清零（会被后续内存分配覆盖，但存在被换页到磁盘/被内存转储捕获的
//!   理论风险）。这是"MVP 阶段的可接受折中"，不是"设计上认为不重要"，如果未来对
//!   凭据安全有更高要求，应引入 `zeroize` 包装读出的 `String`。
//! - 未做"密钥轮换历史清理"——`keyring` 的 `set_password` 是覆盖写，不留旧值副本，
//!   这条不需要额外处理（不像 design.md 提到的"配置文件备份里残留旧凭据"那个风险，
//!   那个风险只存在于候选B/文件方案，keyring 后端天然没有这个问题）。
//!
//! ## ⚠️ 真实踩坑：keyring v4 的 `v1` 兼容层有进程级初始化竞态
//! 实测发现（不是文档摘抄）：`keyring` v4 的 `Entry::new()`（`v1` 兼容层）内部用
//! `SET_CREDENTIAL_STORE.compare_exchange(false, true, ...)` 做**进程级、一次性**的
//! 后端存储初始化——第一个赢得 CAS 的调用者负责真正调用 `keyring_core::set_default_store()`，
//! 但赢得 CAS 和真正完成初始化之间有一个时间窗口。若两个线程在这个窗口内**并发**调用
//! `Entry::new()`，后到达的线程会看到"CAS 已被占用"从而跳过初始化、直接尝试使用一个
//! 还没设置好的默认存储，导致 `Err(NoDefaultStore)`——这不是本机 Credential Manager
//! 不可用，是初始化时序竞态。用 `cargo test --test-threads=1` 单线程跑本模块的测试可以
//! 复现"改成单线程后就全过"，验证了竞态假设。
//!
//! **修复**：本模块所有对 `Entry::new()`/后续操作的调用都收口在下面的
//! `CREDENTIAL_LOCK`（进程内 `Mutex`）里序列化，从根上消除竞态——不是"测试凑巧不并发
//! 就没事"，是运行时任何两处并发调用（比如设置面板保存密钥的同时 sidecar 正要 spawn
//! 读密钥）都不会再触发这个问题。keyring 操作频率很低（用户改设置/进程 spawn 前读一次），
//! 序列化的性能代价可以忽略。

use keyring::Entry;
use std::sync::Mutex;

/// 序列化所有 keyring 操作，避免 `Entry::new()` 的进程级初始化竞态（见上方模块文档）。
static CREDENTIAL_LOCK: Mutex<()> = Mutex::new(());

/// keyring 的 service 名——与其它可能用 keyring 的应用区分命名空间。
const SERVICE_NAME: &str = "aihelper-brain-bridge";
/// keyring 的 user 名——本应用是单用户单助手模型，固定一个逻辑用户即可，不需要
/// 对应到 OS 账户；固定字符串纯粹是 keyring API 要求的一个字段。
const KEY_ACCOUNT: &str = "brain-api-key";

/// 密钥存储错误（不包含密钥值本身，只包含错误描述）。
#[derive(Debug, thiserror::Error)]
pub enum CredentialError {
    #[error("keyring backend error: {0}")]
    Backend(#[from] keyring::Error),
}

/// 把密钥写入系统安全存储（Windows Credential Manager）。
///
/// 调用方应在拿到用户提交的明文密钥后**立即**调用本函数，函数返回后不再持有原始值
/// （由调用方在命令处理函数里保证：拿到 `String` → 调用本函数 → 函数结束，`String`
/// 自然离开作用域被 drop，不额外 clone/存储）。
pub fn set_api_key(value: &str) -> Result<(), CredentialError> {
    set_api_key_at(SERVICE_NAME, KEY_ACCOUNT, value)
}

/// 从系统安全存储读取密钥。返回 `Ok(None)` 表示"从未设置过"（未配置密钥是合法状态，
/// 对应本地无鉴权端点场景），只有真正的后端故障才返回 `Err`。
///
/// **调用时机**：只应在 `sidecar::spawn_gateway` 即将 spawn 子进程、需要把值放进
/// 子进程 `env` 的那一刻调用，取到的值用完即弃，不额外持有。
pub fn get_api_key() -> Result<Option<String>, CredentialError> {
    get_api_key_at(SERVICE_NAME, KEY_ACCOUNT)
}

/// 删除已存储的密钥（用户在设置面板清空密钥输入框时调用）。
/// 若原本就没有设置过，视为成功（幂等）。
pub fn delete_api_key() -> Result<(), CredentialError> {
    delete_api_key_at(SERVICE_NAME, KEY_ACCOUNT)
}

/// 是否已设置密钥（不返回值本身，仅供设置面板展示"已设置"/"未设置"状态，
/// 不暴露明文，也不暴露末几位——`get_api_key` 才返回值，这个函数只返回布尔）。
pub fn has_api_key() -> Result<bool, CredentialError> {
    Ok(get_api_key()?.is_some())
}

// --- 内部可参数化实现（供测试用独立 service/account 名，避免测试触碰生产凭据） ---

fn set_api_key_at(service: &str, account: &str, value: &str) -> Result<(), CredentialError> {
    let _guard = CREDENTIAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let entry = Entry::new(service, account)?;
    entry.set_password(value)?;
    Ok(())
}

fn get_api_key_at(service: &str, account: &str) -> Result<Option<String>, CredentialError> {
    let _guard = CREDENTIAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let entry = Entry::new(service, account)?;
    match entry.get_password() {
        Ok(v) => Ok(Some(v)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn delete_api_key_at(service: &str, account: &str) -> Result<(), CredentialError> {
    let _guard = CREDENTIAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let entry = Entry::new(service, account)?;
    match entry.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ⚠️ 这几个测试会真的读写本机 Windows Credential Manager（不是纯内存 mock）——
    // 已用 `examples/keyring_spike.rs` 独立验证过 keyring crate 本身可用，这里补充
    // 验证本模块的封装逻辑（错误映射、幂等删除、has_api_key 布尔语义）。
    //
    // **关键**：测试全部使用独立的 service/account 名（`*-test` 后缀），
    // **绝不**调用 `set_api_key`/`get_api_key`/`delete_api_key` 这几个公开函数
    // （它们写死用生产环境的 `SERVICE_NAME`/`KEY_ACCOUNT`）——如果开发者本机已经
    // 通过设置面板存了一个真实密钥，用生产 service/account 名跑测试会把它删掉。
    // 这是本文件早期草稿踩过的一个真实设计缺陷，已改为测试专用命名空间隔离。
    //
    // ⚠️ **第二个真实踩坑（本次复核时发现，比上面那条更容易被忽略）**：三个测试原本
    // 共用同一个 `TEST_SERVICE`/`TEST_ACCOUNT` 常量——这在 `cargo test` **默认多线程
    // 并发**执行下会导致测试之间互相踩踏同一份 Windows Credential Manager 条目
    // （比如 `delete_when_not_set_is_idempotent` 的 delete 恰好在
    // `set_get_delete_roundtrip` 的 set 和 get 中间插入执行，导致后者读到 `None`
    // 而不是刚写入的值）。**这与 `CREDENTIAL_LOCK` 修复的 `Entry::new()` 内部初始化
    // 竞态是两个完全不同的问题**——`CREDENTIAL_LOCK` 只序列化单次调用内部的
    // keyring 后端初始化，不会、也不该序列化"测试A的完整读写序列"和"测试B的完整读写
    // 序列"之间的交错，那是测试夹具设计的责任。复核时用默认多线程重跑暴露了这个问题
    // （单线程 `--test-threads=1` 掩盖了它），修复方式是给每个测试分配独立的
    // account 名，不再共享同一个凭据条目。
    //
    // 标 `#[ignore]`：会实际读写 Windows Credential Manager，不适合在无人值守的
    // CI/常规 `cargo test` 里默认跑。手动跑（默认多线程即可，不再需要 --test-threads=1）：
    //   cargo test --lib brain_bridge::credentials -- --ignored

    const TEST_SERVICE: &str = "aihelper-brain-bridge-test";

    #[test]
    #[ignore]
    fn set_get_delete_roundtrip() {
        // 每个测试用独立的 account 名，避免与其它并发跑的测试互相踩踏同一份
        // Windows Credential Manager 条目（见上方模块文档的"第二个真实踩坑"）。
        const ACCOUNT: &str = "test-account-roundtrip";
        let _ = delete_api_key_at(TEST_SERVICE, ACCOUNT); // 确保干净状态
        set_api_key_at(TEST_SERVICE, ACCOUNT, "test-value-123").unwrap();
        assert_eq!(
            get_api_key_at(TEST_SERVICE, ACCOUNT).unwrap(),
            Some("test-value-123".to_string())
        );
        delete_api_key_at(TEST_SERVICE, ACCOUNT).unwrap();
        assert_eq!(get_api_key_at(TEST_SERVICE, ACCOUNT).unwrap(), None);
    }

    #[test]
    #[ignore]
    fn get_returns_none_when_not_set() {
        const ACCOUNT: &str = "test-account-get-none";
        let _ = delete_api_key_at(TEST_SERVICE, ACCOUNT);
        assert_eq!(get_api_key_at(TEST_SERVICE, ACCOUNT).unwrap(), None);
    }

    #[test]
    #[ignore]
    fn delete_when_not_set_is_idempotent() {
        const ACCOUNT: &str = "test-account-idempotent-delete";
        let _ = delete_api_key_at(TEST_SERVICE, ACCOUNT);
        // 再删一次，不应报错。
        assert!(delete_api_key_at(TEST_SERVICE, ACCOUNT).is_ok());
    }
}
