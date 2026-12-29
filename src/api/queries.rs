use super::*;

#[derive(Deserialize)]
pub struct HistoryParams {
    pub start: String,
    pub end: String,
}

pub(super) async fn get_keycounts(
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    state.runtime.ensure_day_bases().map_err(|error| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": error })),
        )
    })?;
    let guard = state.data.read();
    let counts = guard.get_key_counts();
    Ok(Json(json!(counts)))
}

/// Daily total keystroke counts across a date range, used by the trend chart.
pub(super) async fn get_daily_totals(
    State(state): State<AppState>,
    Query(params): Query<HistoryParams>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    NaiveDate::parse_from_str(&params.start, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;
    NaiveDate::parse_from_str(&params.end, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;

    let db = state.db.clone();
    let start = params.start.clone();
    let end = params.end.clone();
    let result = match tokio::task::spawn_blocking(move || {
        let db = db.lock();
        db.daily_totals_checked(&start, &end)
    })
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(err)) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err})),
            ));
        }
        Err(_) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "Database query failed."})),
            ));
        }
    };
    let series: Vec<Value> = result
        .into_iter()
        .map(|(date, total)| json!({ "date": date, "total": total }))
        .collect();
    Ok(Json(json!(series)))
}

/// Per-day peak KPS/CPS across a date range, used by the stats page.
pub(super) async fn get_daily_summary(
    State(state): State<AppState>,
    Query(params): Query<HistoryParams>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    NaiveDate::parse_from_str(&params.start, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;
    NaiveDate::parse_from_str(&params.end, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;

    let db = state.db.clone();
    let start = params.start.clone();
    let end = params.end.clone();
    let result = match tokio::task::spawn_blocking(move || {
        let db = db.lock();
        db.peaks_checked(&start, &end)
    })
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(err)) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err})),
            ));
        }
        Err(_) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "Database query failed."})),
            ));
        }
    };
    let series: Vec<Value> = result
        .into_iter()
        .map(|(date, kps, cps)| json!({ "date": date, "peak_kps": kps, "peak_cps": cps }))
        .collect();
    Ok(Json(json!(series)))
}

/// Per-app (keys, clicks) aggregated across a date range, used by the
/// stats page "top apps" ranking.
pub(super) async fn get_daily_app_stats(
    State(state): State<AppState>,
    Query(params): Query<HistoryParams>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    NaiveDate::parse_from_str(&params.start, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;
    NaiveDate::parse_from_str(&params.end, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;

    let db = state.db.clone();
    let start = params.start.clone();
    let end = params.end.clone();
    let result = match tokio::task::spawn_blocking(move || {
        let db = db.lock();
        db.apps_checked(&start, &end)
    })
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(err)) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err})),
            ));
        }
        Err(_) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "Database query failed."})),
            ));
        }
    };

    // Sort by total activity (keys + clicks) descending for a ranking view.
    let mut ranked: Vec<(String, u64, u64)> = result
        .into_iter()
        .map(|(app, (keys, clicks))| (app, keys, clicks))
        .collect();
    ranked.sort_by(|a, b| (b.1 + b.2).cmp(&(a.1 + a.2)));

    let series: Vec<Value> = ranked
        .into_iter()
        .map(|(app, keys, clicks)| {
            json!({ "app": app, "keys": keys, "clicks": clicks, "total": keys + clicks })
        })
        .collect();
    Ok(Json(json!(series)))
}

/// Daily aggregate upload/download traffic plus live speed, range and
/// all-time totals. Same report shape as the desktop `get_network_report`.
pub(super) async fn get_network(
    State(state): State<AppState>,
    Query(params): Query<HistoryParams>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    NaiveDate::parse_from_str(&params.start, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;
    NaiveDate::parse_from_str(&params.end, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;
    let runtime = state.runtime.clone();
    let start = params.start.clone();
    let end = params.end.clone();
    match tokio::task::spawn_blocking(move || runtime.network_report(&start, &end)).await {
        Ok(Ok(report)) => Ok(Json(report)),
        Ok(Err(err)) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": err})),
        )),
        Err(_) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "Network report failed."})),
        )),
    }
}

pub(super) async fn get_history(
    State(state): State<AppState>,
    Query(params): Query<HistoryParams>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    NaiveDate::parse_from_str(&params.start, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;
    NaiveDate::parse_from_str(&params.end, "%Y-%m-%d").map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Invalid date format, please use YYYY-MM-DD."})),
        )
    })?;

    let db = state.db.clone();
    let start = params.start.clone();
    let end = params.end.clone();
    let result = match tokio::task::spawn_blocking(move || {
        let db = db.lock();
        db.stats_range_checked(&start, &end)
    })
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(err)) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": err})),
            ));
        }
        Err(_) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "Database query failed."})),
            ));
        }
    };
    Ok(Json(json!(result)))
}
