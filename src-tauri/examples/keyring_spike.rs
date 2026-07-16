// keyring spike：验证 Windows Credential Manager 后端在本机真能存取密钥。
// 手动跑：cargo run --example keyring_spike
use keyring::Entry;

fn main() {
    let service = "aihelper-brain-bridge-spike";
    let user = "test-user";
    let secret = "sk-test-secret-12345";

    println!("=== keyring spike: Windows Credential Manager ===");

    let entry = Entry::new(service, user).expect("Entry::new should succeed");

    println!("[1] 写入密钥...");
    entry.set_password(secret).expect("set_password should succeed");
    println!("    OK");

    println!("[2] 读取密钥...");
    let read_back = entry.get_password().expect("get_password should succeed");
    println!("    读到: {read_back}");
    assert_eq!(read_back, secret, "读回的值应与写入值一致");
    println!("    OK: 值一致");

    println!("[3] 删除密钥...");
    entry.delete_credential().expect("delete_credential should succeed");
    println!("    OK");

    println!("[4] 删除后再读，应该失败...");
    match entry.get_password() {
        Ok(v) => println!("    意外：删除后仍读到值: {v}（这是个问题）"),
        Err(e) => println!("    OK: 正确返回错误: {e}"),
    }

    println!("\n=== 结论：keyring crate 在本机 Windows 上工作正常 ===");
}
