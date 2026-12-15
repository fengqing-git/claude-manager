//! What the plugin says, in the four languages of the app.

use claude_manager_plugin::Error;

use crate::alerts::{Reading, THRESHOLDS, Window};

#[derive(Clone, Copy)]
enum Language {
    ZhTw,
    ZhCn,
    En,
    Ja,
}

pub struct Text(Language);

impl Text {
    pub fn new(language: &str) -> Self {
        Self(match language {
            "zh-TW" | "zh-HK" | "zh-Hant" => Language::ZhTw,
            "zh-CN" | "zh" | "zh-Hans" => Language::ZhCn,
            "ja" => Language::Ja,
            _ => Language::En,
        })
    }

    pub fn started(&self) -> &'static str {
        match self.0 {
            Language::ZhTw => "每 5 分鐘看一次各帳號的用量，超過 80% 和 95% 時通知。",
            Language::ZhCn => "每 5 分钟查看一次各账号的用量，超过 80% 和 95% 时通知。",
            Language::En => {
                "Checking every account's usage every 5 minutes; alerts at 80% and 95%."
            }
            Language::Ja => {
                "5 分ごとに各アカウントの使用量を確認し、80% と 95% を超えたら通知します。"
            }
        }
    }

    /// What the first start says. `highest` is the highest usage read, if any was.
    pub fn welcome(&self, accounts: usize, highest: Option<&Reading>) -> (String, String) {
        let title = match self.0 {
            Language::ZhTw => "額度提醒已開啟",
            Language::ZhCn => "额度提醒已开启",
            Language::En => "Quota Alerts is on",
            Language::Ja => "利用枠アラートをオンにしました",
        };
        if accounts == 0 {
            let body = match self.0 {
                Language::ZhTw => {
                    "還沒有帳號。加入帳號後，每 5 分鐘看一次用量，超過 80% 和 95% 時通知你。"
                }
                Language::ZhCn => {
                    "还没有账号。添加账号后，每 5 分钟查看一次用量，超过 80% 和 95% 时通知你。"
                }
                Language::En => {
                    "No accounts yet. Once you add one, its usage is checked every 5 minutes; you’ll hear when it passes 80% and 95%."
                }
                Language::Ja => {
                    "まだアカウントがありません。追加すると 5 分ごとに使用量を確認し、80% と 95% を超えたらお知らせします。"
                }
            };
            return (title.to_owned(), body.to_owned());
        }
        let intro = match self.0 {
            Language::ZhTw => format!("每 5 分鐘看一次 {accounts} 個帳號的用量，超過 80% 和 95% 時通知你。"),
            Language::ZhCn => format!("每 5 分钟查看一次 {accounts} 个账号的用量，超过 80% 和 95% 时通知你。"),
            Language::En if accounts == 1 => {
                "Checking the usage of 1 account every 5 minutes; you’ll hear when it passes 80% and 95%.".to_owned()
            }
            Language::En => {
                format!("Checking the usage of {accounts} accounts every 5 minutes; you’ll hear when one passes 80% and 95%.")
            }
            Language::Ja => format!("{accounts} 個のアカウントの使用量を 5 分ごとに確認し、80% と 95% を超えたらお知らせします。"),
        };
        let now = match highest {
            // An alert follows at once.
            Some(reading) if reading.percent >= THRESHOLDS[0] => String::new(),
            Some(reading) => {
                let usage = self.alert_title(reading);
                match self.0 {
                    Language::ZhTw | Language::ZhCn => format!("目前最高：{usage}。"),
                    Language::En => format!(" Highest now: {usage}."),
                    Language::Ja => format!("現在いちばん高いのは「{usage}」です。"),
                }
            }
            None => match self.0 {
                Language::ZhTw => "目前還沒有讀到用量。",
                Language::ZhCn => "目前还没有读到用量。",
                Language::En => " No usage has been read yet.",
                Language::Ja => "まだ使用量を読み取れていません。",
            }
            .to_owned(),
        };
        (title.to_owned(), intro + &now)
    }

    pub fn alert_title(&self, reading: &Reading) -> String {
        let (name, percent) = (&reading.name, reading.percent);
        match (self.0, reading.window) {
            (Language::ZhTw, Window::FiveHour) => format!("{name}的 5 小時額度已用 {percent}%"),
            (Language::ZhTw, Window::Weekly) => format!("{name}的每週額度已用 {percent}%"),
            (Language::ZhCn, Window::FiveHour) => format!("{name}的 5 小时额度已用 {percent}%"),
            (Language::ZhCn, Window::Weekly) => format!("{name}的每周额度已用 {percent}%"),
            (Language::En, Window::FiveHour) => {
                format!("{name} has used {percent}% of its 5-hour usage")
            }
            (Language::En, Window::Weekly) => {
                format!("{name} has used {percent}% of its weekly usage")
            }
            (Language::Ja, Window::FiveHour) => format!("{name}の 5 時間枠を {percent}% 使用"),
            (Language::Ja, Window::Weekly) => format!("{name}の週間枠を {percent}% 使用"),
        }
    }

    /// `resets_in` is in milliseconds.
    pub fn alert_body(&self, threshold: u8, resets_in: Option<u64>) -> String {
        match (self.0, resets_in.map(|ms| self.duration(ms))) {
            (Language::ZhTw, Some(time)) => format!("約 {time}後重置"),
            (Language::ZhTw, None) => format!("已超過 {threshold}% 的提醒門檻"),
            (Language::ZhCn, Some(time)) => format!("约 {time}后重置"),
            (Language::ZhCn, None) => format!("已超过 {threshold}% 的提醒门槛"),
            (Language::En, Some(time)) => format!("It resets in about {time}."),
            (Language::En, None) => format!("Past the {threshold}% mark."),
            (Language::Ja, Some(time)) => format!("約 {time}後にリセット"),
            (Language::Ja, None) => format!("{threshold}% を超えました"),
        }
    }

    pub fn usage_line(&self, name: &str, five_hour: Option<u8>, weekly: Option<u8>) -> String {
        let percent = |reading: Option<u8>| {
            reading.map_or_else(|| "—".to_owned(), |percent| format!("{percent}%"))
        };
        let (five_hour, weekly) = (percent(five_hour), percent(weekly));
        match self.0 {
            Language::ZhTw => format!("{name}：5 小時 {five_hour}，每週 {weekly}"),
            Language::ZhCn => format!("{name}：5 小时 {five_hour}，每周 {weekly}"),
            Language::En => format!("{name}: 5-hour {five_hour}, weekly {weekly}"),
            Language::Ja => format!("{name}：5 時間 {five_hour}、週間 {weekly}"),
        }
    }

    pub fn failed(&self, error: &Error) -> String {
        match self.0 {
            Language::ZhTw => format!("讀不到用量：{error}"),
            Language::ZhCn => format!("读不到用量：{error}"),
            Language::En => format!("Could not read the usage: {error}"),
            Language::Ja => format!("使用量を読み取れません：{error}"),
        }
    }

    pub fn failed_for(&self, name: &str, error: &Error) -> String {
        match self.0 {
            Language::ZhTw => format!("讀不到{name}的用量：{error}"),
            Language::ZhCn => format!("读不到{name}的用量：{error}"),
            Language::En => format!("Could not read {name}'s usage: {error}"),
            Language::Ja => format!("{name}の使用量を読み取れません：{error}"),
        }
    }

    pub fn not_sent(&self, error: &Error) -> String {
        match self.0 {
            Language::ZhTw => format!("通知沒有送出：{error}"),
            Language::ZhCn => format!("通知没有发出：{error}"),
            Language::En => format!("The notification was not sent: {error}"),
            Language::Ja => format!("通知を送れませんでした：{error}"),
        }
    }

    fn duration(&self, ms: u64) -> String {
        let minutes = (ms / 60_000).max(1);
        let (days, hours, minutes) = (minutes / 1_440, minutes / 60 % 24, minutes % 60);
        let (day, hour, minute, alone) = match self.0 {
            Language::ZhTw => (" 天", " 小時", " 分", " 分鐘"),
            Language::ZhCn => (" 天", " 小时", " 分", " 分钟"),
            Language::En => (
                if days == 1 { " day" } else { " days" },
                " hr",
                " min",
                " min",
            ),
            Language::Ja => (" 日", " 時間", " 分", " 分"),
        };
        match (days, hours, minutes) {
            (0, 0, minutes) => format!("{minutes}{alone}"),
            (0, hours, 0) => format!("{hours}{hour}"),
            (0, hours, minutes) => format!("{hours}{hour} {minutes}{minute}"),
            (days, 0, _) => format!("{days}{day}"),
            (days, hours, _) => format!("{days}{day} {hours}{hour}"),
        }
    }
}
