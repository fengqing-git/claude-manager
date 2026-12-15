use super::*;

#[test]
fn ids_of_plugins_loaded_from_folders_are_their_own() {
    let id = folder_plugin_id("weather-helper");
    assert_eq!(id, folder_plugin_id("weather-helper"));
    assert_ne!(id, folder_plugin_id("weather"));
    let parsed = uuid::Uuid::try_parse(&id).unwrap();
    assert_eq!(parsed.get_version_num(), 8);
    assert!(super::super::names::is_plugin_id(&id));
}
