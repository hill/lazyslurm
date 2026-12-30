use std::sync::Arc;

use lazyslurm::slurm::SlurmFixture;
use lazyslurm::ui::{App, AppEvent, AppState, events::handle_key_event};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn fixture_app(name: &str) -> (App, Arc<SlurmFixture>) {
    let fixture = Arc::new(SlurmFixture::new(format!("tests/fixtures/{name}")));
    let app = App::with_executor(fixture.clone());
    (app, fixture)
}

#[tokio::test]
async fn cancel_applies_to_snapshotted_job_even_if_selection_moves() {
    let (mut app, fixture) = fixture_app("basic");
    app.refresh_jobs().await.unwrap();

    let target_id = app.selected_job.as_ref().unwrap().job_id.clone();
    app.open_cancel_popup();

    // The list keeps refreshing and the selection moves while the popup is open
    app.select_next_job();
    app.select_next_job();
    app.refresh_jobs().await.unwrap();

    app.confirm_cancel().await.unwrap();

    assert_eq!(*fixture.cancelled.lock().unwrap(), vec![target_id]);
}

#[tokio::test]
async fn dismissing_cancel_popup_cancels_nothing() {
    let (mut app, fixture) = fixture_app("basic");
    app.refresh_jobs().await.unwrap();

    app.open_cancel_popup();
    app.dismiss_cancel_popup();
    app.confirm_cancel().await.unwrap();

    assert!(fixture.cancelled.lock().unwrap().is_empty());
    assert!(app.cancel_target.is_none());
}

#[tokio::test]
async fn refresh_follows_selected_job_by_id() {
    let (mut app, _) = fixture_app("basic");
    app.refresh_jobs().await.unwrap();

    app.select_next_job();
    let selected_id = app.selected_job.as_ref().unwrap().job_id.clone();

    // A job above the selection disappears between refreshes
    app.job_list.jobs.remove(0);
    app.sync_selection(Some(&selected_id));

    assert_eq!(app.selected_job_index, 0);
    assert_eq!(app.selected_job.as_ref().unwrap().job_id, selected_id);
}

#[tokio::test]
async fn background_refresh_delivers_jobs_through_events() {
    let (mut app, _) = fixture_app("basic");

    app.start_refresh();
    assert!(app.is_loading);
    assert!(app.job_list.jobs.is_empty());

    // Let the spawned fetch run, then apply its result
    for _ in 0..100 {
        tokio::task::yield_now().await;
        app.drain_events();
        if !app.job_list.jobs.is_empty() {
            break;
        }
    }

    assert_eq!(app.job_list.jobs.len(), 3);
    assert!(!app.is_loading);
}

#[tokio::test]
async fn toggle_all_users_flips_between_me_and_everyone() {
    let (mut app, _) = fixture_app("cluster");
    app.current_user = Some("hilltj".into());
    app.my_user = Some("hilltj".into());

    app.toggle_all_users();
    assert_eq!(app.current_user, None, "first toggle shows all users");

    app.toggle_all_users();
    assert_eq!(
        app.current_user.as_deref(),
        Some("hilltj"),
        "second toggle restores my user"
    );
}

#[tokio::test]
async fn fairshare_fetch_populates_usage_rows() {
    let (mut app, _) = fixture_app("cluster");
    app.start_fairshare_refresh();
    assert!(app.fairshare_loading);

    for _ in 0..100 {
        tokio::task::yield_now().await;
        app.drain_events();
        if !app.fairshare.is_empty() {
            break;
        }
    }

    assert!(!app.fairshare_loading);
    assert!(app.fairshare.iter().any(|e| e.user == "alice"));
    // The account-aggregate row (empty user) must not appear.
    assert!(app.fairshare.iter().all(|e| !e.user.is_empty()));
}

#[tokio::test]
async fn stale_fetch_results_are_dropped_after_filter_change() {
    let (mut app, _) = fixture_app("basic");
    app.refresh_jobs().await.unwrap();
    assert_eq!(app.job_list.jobs.len(), 3);

    // Filter changes while a fetch from the old filter is still in flight
    app.invalidate_and_refresh();
    app.event_sender
        .send(AppEvent::JobsFetched {
            generation: 0,
            result: Ok(vec![]),
        })
        .unwrap();
    app.drain_events();

    // The stale empty result must not clobber the list
    assert_eq!(app.job_list.jobs.len(), 3);
}

#[tokio::test]
async fn selection_clamps_when_job_list_shrinks() {
    let (mut app, _) = fixture_app("basic");
    app.refresh_jobs().await.unwrap();

    app.select_next_job();
    app.select_next_job();
    assert_eq!(app.selected_job_index, 2);

    // The whole list empties out
    let (empty_app, _) = fixture_app("empty");
    app.executor = empty_app.executor.clone();
    app.refresh_jobs().await.unwrap();

    assert_eq!(app.selected_job_index, 0);
    assert!(app.selected_job.is_none());
}

#[tokio::test]
async fn user_search_popup_accepts_all_and_empty_as_all_users() {
    let (mut app, _) = fixture_app("cluster");
    app.current_user = Some("alice".into());

    // Typing "all" in the user search popup clears the user filter.
    app.state = AppState::UserSearchPopup;
    app.input = "all".into();
    handle_key_event(&mut app, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
        .await
        .unwrap();
    assert_eq!(app.current_user, None);
    assert_eq!(app.state, AppState::Normal);

    // Typing a specific username sets the user filter.
    app.state = AppState::UserSearchPopup;
    app.input = "bob".into();
    handle_key_event(&mut app, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
        .await
        .unwrap();
    assert_eq!(app.current_user.as_deref(), Some("bob"));

    // Submitting an empty (or whitespace-only) string also clears the user filter.
    app.state = AppState::UserSearchPopup;
    app.input = "   ".into();
    handle_key_event(&mut app, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
        .await
        .unwrap();
    assert_eq!(app.current_user, None);
}

#[test]
fn cli_all_and_blank_user_clear_user_filter() {
    assert_eq!(App::with_cli(None, None, true).current_user, None);
    assert_eq!(
        App::with_cli(Some("alice".into()), None, true).current_user,
        None
    );
    assert_eq!(
        App::with_cli(Some("all".into()), None, false).current_user,
        None
    );
    assert_eq!(
        App::with_cli(Some("".into()), None, false).current_user,
        None
    );
    assert_eq!(
        App::with_cli(Some("alice".into()), None, false)
            .current_user
            .as_deref(),
        Some("alice")
    );
}
