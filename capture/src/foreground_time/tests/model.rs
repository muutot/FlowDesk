use super::*;

#[test]
fn categorize_maps_common_processes() {
    assert_eq!(categorize("Code.exe"), Category::Code);
    assert_eq!(categorize("chrome.exe"), Category::Browse);
    assert_eq!(categorize("WINWORD.EXE"), Category::Office);
    assert_eq!(categorize("steam.exe"), Category::Game);
    assert_eq!(categorize("totally-unknown.exe"), Category::Other);
}
