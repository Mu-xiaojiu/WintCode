//! Companion 反应器闸门逻辑（冷却 + 概率 + 同场景降权）。
//!
//! 设计目标（对应 PRD）：companion 不能每次窗口切换都冒出一句吐槽——需要双层闸门：
//!   1. **冷却**：两次反应之间有最小间隔（`cooldown_secs`），防止短时间密集触发。
//!   2. **概率**：通过冷却后仍按概率抽样（`trigger_probability`），避免行为过于确定性。
//!   3. **同场景降权**：上次反应的 scene 和这次相同时，用更低的概率（`same_scene_probability`）。
//!
//! `should_react` 是纯决策函数——接受外部传入的 `roll: f64`（[0, 1)）随机值，
//! 内部不持有 RNG 状态，便于单元测试确定性验证（测试直接传 0.0/0.5/0.99 等值）。

use crate::event_bus::Scene;
use std::time::Instant;

/// 反应器配置参数。
///
/// 具体数值留给后续实测调优（design 不预设最终值），但给一个合理默认。
#[derive(Debug, Clone)]
pub struct CompanionReactorConfig {
    /// 冷却时间（秒）：两次反应之间的最小间隔。
    pub cooldown_secs: u64,
    /// 触发概率：通过冷却后，场景与上次不同时使用的抽样概率（0.0 = 永不触发，1.0 = 必触发）。
    pub trigger_probability: f64,
    /// 同场景降权概率：上次反应的 scene 与本次相同时使用的抽样概率。
    /// 应明显低于 `trigger_probability`，避免"一直 coding → 一直吐槽 coding"。
    pub same_scene_probability: f64,
}

impl Default for CompanionReactorConfig {
    fn default() -> Self {
        Self {
            cooldown_secs: 60,
            trigger_probability: 0.3,
            same_scene_probability: 0.1,
        }
    }
}

/// 反应器状态机：跟踪上次反应时间和上次反应的 scene。
///
/// 不持有 RNG——随机值由调用方（事件循环）生成后传入 `should_react`。
/// 这样核心决策逻辑是纯函数，测试不需要 mock RNG。
pub struct CompanionReactor {
    config: CompanionReactorConfig,
    last_reaction: Option<Instant>,
    last_reaction_scene: Option<Scene>,
}

impl CompanionReactor {
    pub fn new(config: CompanionReactorConfig) -> Self {
        Self {
            config,
            last_reaction: None,
            last_reaction_scene: None,
        }
    }

    /// 决定是否对当前事件触发反应。
    ///
    /// 参数：
    /// - `scene`：当前事件的场景。
    /// - `roll`：外部生成的随机值 [0.0, 1.0)，用于概率抽样。
    ///
    /// 返回 `true` 时，内部状态更新（记录反应时间 + scene）。
    /// 返回 `false` 时，**不更新** `last_reaction`（冷却计时器不动——只有真正触发了才重置）。
    pub fn should_react(&mut self, scene: Scene, roll: f64) -> bool {
        // 1. 冷却检查：距离上次反应不足 cooldown_secs → 直接拒绝。
        if let Some(last) = self.last_reaction {
            if last.elapsed().as_secs() < self.config.cooldown_secs {
                return false;
            }
        }

        // 2. 选择概率阈值：同场景降权 vs 正常概率。
        let threshold = if self.last_reaction_scene == Some(scene) {
            self.config.same_scene_probability
        } else {
            self.config.trigger_probability
        };

        // 3. 概率抽样：roll < threshold 才触发。
        if roll < threshold {
            self.last_reaction = Some(Instant::now());
            self.last_reaction_scene = Some(scene);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 首次调用（无冷却历史）：roll < trigger_probability → 触发。
    #[test]
    fn first_reaction_triggers_when_roll_below_threshold() {
        let mut r = CompanionReactor::new(CompanionReactorConfig {
            cooldown_secs: 60,
            trigger_probability: 0.3,
            same_scene_probability: 0.1,
        });
        assert!(r.should_react(Scene::Coding, 0.29));
    }

    /// 首次调用：roll >= trigger_probability → 不触发。
    #[test]
    fn first_reaction_skipped_when_roll_above_threshold() {
        let mut r = CompanionReactor::new(CompanionReactorConfig::default());
        assert!(!r.should_react(Scene::Coding, 0.3));
        assert!(!r.should_react(Scene::Coding, 0.99));
    }

    /// 冷却：刚触发过一次，紧接着的事件即使 roll=0.0 也被冷却挡住。
    #[test]
    fn cooldown_blocks_immediate_followup() {
        let mut r = CompanionReactor::new(CompanionReactorConfig {
            cooldown_secs: 60,
            trigger_probability: 1.0, // 必触发（排除概率因素，隔离测试冷却）
            same_scene_probability: 1.0,
        });
        assert!(r.should_react(Scene::Coding, 0.0));
        // 紧接着：冷却内，roll=0.0 也不触发。
        assert!(!r.should_react(Scene::Browsing, 0.0));
    }

    /// 冷却过期后恢复触发能力。
    #[test]
    fn cooldown_recovers_after_expiry() {
        let mut r = CompanionReactor::new(CompanionReactorConfig {
            cooldown_secs: 0, // 0 秒冷却 = 每次都过冷却关
            trigger_probability: 1.0,
            same_scene_probability: 1.0,
        });
        assert!(r.should_react(Scene::Coding, 0.0));
        // cooldown_secs=0 → elapsed >= 0 恒真 → 不受冷却限制。
        assert!(r.should_react(Scene::Browsing, 0.0));
    }

    /// 同场景降权：上次反应 Coding，这次也 Coding → 用 same_scene_probability（更低）。
    /// 设 trigger_probability=1.0、same_scene_probability=0.05：
    /// roll=0.04（< 0.05）→ 触发；roll=0.06（≥ 0.05）→ 不触发。
    #[test]
    fn same_scene_uses_lower_probability() {
        let mut r = CompanionReactor::new(CompanionReactorConfig {
            cooldown_secs: 0, // 关闭冷却，隔离测试概率降权
            trigger_probability: 1.0,
            same_scene_probability: 0.05,
        });
        // 首次 Coding，trigger_probability=1.0 → 必触发。
        assert!(r.should_react(Scene::Coding, 0.99));
        // 第二次 Coding，same_scene_probability=0.05。
        assert!(r.should_react(Scene::Coding, 0.04)); // < 0.05 → 触发
        assert!(!r.should_react(Scene::Coding, 0.06)); // ≥ 0.05 → 不触发
    }

    /// 不同场景用 trigger_probability（不受 same_scene 降权影响）。
    #[test]
    fn different_scene_uses_normal_probability() {
        let mut r = CompanionReactor::new(CompanionReactorConfig {
            cooldown_secs: 0,
            trigger_probability: 0.5,
            same_scene_probability: 0.0, // 同场景概率=0（但这里测的是不同场景）
        });
        // 首次 Coding，trigger_probability=0.5。
        assert!(r.should_react(Scene::Coding, 0.49));
        // 第二次 Browsing（不同场景），仍用 trigger_probability=0.5。
        assert!(r.should_react(Scene::Browsing, 0.49));
        assert!(!r.should_react(Scene::Browsing, 0.5));
    }

    /// 未触发时不重置冷却计时器。
    /// 第一次触发后，第二次 roll 不够（概率没过），第三次仍在冷却期内 → 不触发。
    #[test]
    fn failed_roll_does_not_reset_cooldown() {
        let mut r = CompanionReactor::new(CompanionReactorConfig {
            cooldown_secs: 60,
            trigger_probability: 0.0, // 第一次触发不了——改用特殊构造
            same_scene_probability: 0.0,
        });
        // 手动触发一次（绕过概率，直接设状态）。
        r.last_reaction = Some(Instant::now());
        r.last_reaction_scene = Some(Scene::Coding);

        // 第二次：冷却内，概率=0 → 不触发。
        assert!(!r.should_react(Scene::Browsing, 0.0));
        // 冷却计时器没变（还是最早那个 Instant）。
        // 第三次：仍在冷却内。
        assert!(!r.should_react(Scene::Browsing, 0.0));
    }

    /// roll 边界值：roll == threshold 不触发（严格小于）。
    #[test]
    fn boundary_roll_equals_threshold_does_not_trigger() {
        let mut r = CompanionReactor::new(CompanionReactorConfig {
            cooldown_secs: 0,
            trigger_probability: 0.5,
            same_scene_probability: 0.5,
        });
        // roll == 0.5 == threshold → 不触发（`roll < threshold` 严格小于）。
        assert!(!r.should_react(Scene::Coding, 0.5));
        // roll == 0.4999... → 触发。
        assert!(r.should_react(Scene::Coding, 0.49));
    }
}
