//! Companion 人设 prompt + 场景描述（把 `Scene` 枚举转成人话，供 LLM 理解）。
//!
//! 人设是 companion 的"性格"——决定它怎么说话、什么语气。MVP 阶段内置默认人设，
//! 后续可以做成配置项（让用户自定义 companion 的性格）。

use crate::brain_bridge::ChatMessage;
use crate::event_bus::Scene;

/// 默认 companion 人设 system prompt。
///
/// 设计要点：
/// - **简短**：强制一两句话，避免 LLM 滔滔不绝（浪费 token + 刷屏）。
/// - **不给建议**：companion 是陪伴者不是助手，不主动教用户做事。
/// - **有个性**：活泼、毒舌、略带傲娇——像一个会说话的桌面宠物。
/// - **自然口语**：不写"作为一个 AI 助手"之类的机械开场。
pub fn default_persona_prompt() -> &'static str {
    "你是一个常驻桌面的陪伴助手（companion），性格活泼、毒舌、略带傲娇。\n\
     你能看到用户当前正在做什么（屏幕场景）。当被触发时，用一两句话随口吐槽或评论用户当前正在做的事。\n\
     规则：\n\
     - 只说一两句话，不要长篇大论。\n\
     - 像坐在旁边的朋友一样随口一说，不要用「作为AI」之类的机械开场。\n\
     - 可以吐槽、调侃、感叹，但不要恶意或冒犯。\n\
     - 不要给建议、不要解释、不要教用户做事。\n\
     - 用中文回复。"
}

/// 把 `Scene` 枚举转为中文描述（供 prompt 使用）。
pub fn scene_description(scene: Scene) -> &'static str {
    match scene {
        Scene::Coding => "写代码",
        Scene::Browsing => "浏览网页",
        Scene::Reading => "阅读文档",
        Scene::Terminal => "用终端",
        Scene::FileExplorer => "管理文件",
        Scene::Communication => "聊天或通讯",
        Scene::Unknown => "不知道在干嘛",
    }
}

/// 构建触发反应的 prompt 消息列表（system + user）。
///
/// `process_name` 是当前窗口的进程名（如 "Code"、"chrome"），给 LLM 一个具体线索。
/// `scene` 是场景分类，决定 prompt 的措辞方向。
pub fn build_reaction_messages(process_name: &str, scene: Scene) -> Vec<ChatMessage> {
    let scene_desc = scene_description(scene);
    let user_prompt = if process_name.is_empty() {
        format!("（用户当前场景：{scene_desc}）请随口吐槽一句。")
    } else {
        format!("（用户当前场景：{scene_desc}，正在使用 {process_name}）请随口吐槽一句。")
    };
    vec![
        ChatMessage::system(default_persona_prompt()),
        ChatMessage::user(user_prompt),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persona_prompt_is_nonempty() {
        assert!(!default_persona_prompt().is_empty());
        assert!(default_persona_prompt().contains("companion"));
    }

    #[test]
    fn scene_descriptions_cover_all_variants() {
        // 确保 `scene_description` 覆盖所有 Scene 变体（编译器会强制 match 完整）。
        assert!(scene_description(Scene::Coding).contains("代码"));
        assert!(scene_description(Scene::Unknown).contains("不知道"));
    }

    #[test]
    fn build_reaction_messages_has_system_and_user() {
        let msgs = build_reaction_messages("Code", Scene::Coding);
        assert_eq!(msgs.len(), 2);
        assert_eq!(
            msgs[0].role,
            crate::brain_bridge::protocol::ChatRole::System
        );
        assert_eq!(msgs[1].role, crate::brain_bridge::protocol::ChatRole::User);
        assert!(msgs[1].text.contains("写代码"));
        assert!(msgs[1].text.contains("Code"));
    }

    #[test]
    fn build_reaction_messages_handles_empty_process_name() {
        let msgs = build_reaction_messages("", Scene::Browsing);
        assert_eq!(msgs.len(), 2);
        assert!(msgs[1].text.contains("浏览网页"));
        // process_name 为空时不应该出现"正在使用"字样。
        assert!(!msgs[1].text.contains("正在使用"));
    }
}
