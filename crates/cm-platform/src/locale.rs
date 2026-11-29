/// The Mac's preferred locale, such as `zh-Hant-TW` or `en-US`.
pub fn system_locale() -> Option<String> {
    sys_locale::get_locale()
}
