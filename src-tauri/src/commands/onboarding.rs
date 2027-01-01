use crate::onboarding::{OnboardingStatus, OnboardingStore};
use flowdesk::update::local_update_clock;

#[tauri::command]
pub(crate) fn get_onboarding_status(
    state: tauri::State<'_, OnboardingStore>,
) -> OnboardingStatus {
    state.status()
}

#[tauri::command]
pub(crate) fn take_pending_onboarding(state: tauri::State<'_, OnboardingStore>) -> bool {
    state.take_pending()
}

#[tauri::command]
pub(crate) fn complete_onboarding(
    state: tauri::State<'_, OnboardingStore>,
) -> Result<OnboardingStatus, String> {
    let (_, now) = local_update_clock();
    state.complete(&now)
}
