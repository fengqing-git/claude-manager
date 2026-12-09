//! The preset roles' names, which the old tables leave to the app.

use cm_model::Language;

/// A preset's name in the person's language.
pub(in crate::crew) fn preset_name(preset: &str, language: Language) -> &'static str {
    let names = match preset {
        "lead" => ["Pilot", "駕駛員", "驾驶员", "パイロット"],
        "research" => ["Research", "調研", "调研", "調査"],
        "product" => ["Product planning", "產品規劃", "产品规划", "プロダクト企画"],
        "architecture" => ["Architecture", "架構設計", "架构设计", "アーキテクチャ設計"],
        "ui_design" => ["UI design", "UI 設計", "UI 设计", "UI デザイン"],
        "coding" => ["Coding", "程式設計", "程序设计", "プログラミング"],
        "code_review" => ["Code review", "程式碼審查", "代码审查", "コードレビュー"],
        "testing" => ["Testing", "測試", "测试", "テスト"],
        "debugging" => ["Debugging", "調試", "调试", "デバッグ"],
        "acceptance" => ["Acceptance", "驗收", "验收", "受け入れ確認"],
        "operations" => ["Operations", "運維", "运维", "運用"],
        "docs" => ["Docs", "文件撰寫", "文档撰写", "ドキュメント作成"],
        _ => ["Member", "成員", "成员", "メンバー"],
    };
    pick(names, language)
}

/// The goal that holds an account's tasks of before teams.
pub(super) fn records(language: Language) -> &'static str {
    pick(
        ["Earlier records", "舊協作紀錄", "旧协作记录", "以前の記録"],
        language,
    )
}

fn pick(names: [&'static str; 4], language: Language) -> &'static str {
    let [en, zh_tw, zh_cn, ja] = names;
    match language {
        Language::En => en,
        Language::ZhTw => zh_tw,
        Language::ZhCn => zh_cn,
        Language::Ja => ja,
    }
}
