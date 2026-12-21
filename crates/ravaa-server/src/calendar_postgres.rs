//! Implementasi API kalender untuk PostgreSQL.

use axum::{
    body::Bytes,
    extract::{Extension, Path, Query, State},
    Json,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;

use crate::{
    auth::AuthUser,
    db::prisma_now,
    error::{ApiError, ApiResult},
    state::AppState,
    util::new_id,
};

#[derive(Default, Deserialize)]
pub struct RangeQuery {
    #[serde(rename = "calendarId")]
    pub calendar_id: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
}

fn parse_datetime(v: Option<&Value>, field: &str) -> ApiResult<Option<DateTime<Utc>>> {
    let Some(v) = v else { return Ok(None) };
    let Some(s) = v.as_str() else {
        return Err(ApiError::bad_request(format!("{field} must be ISO-8601")));
    };
    DateTime::parse_from_rfc3339(s)
        .map(|d| Some(d.with_timezone(&Utc)))
        .map_err(|_| ApiError::bad_request(format!("{field} must be ISO-8601")))
}
fn parse_body(bytes: &Bytes) -> ApiResult<Value> {
    serde_json::from_slice(bytes).map_err(|_| ApiError::bad_request("Invalid JSON"))
}

fn calendar_json(r: &sqlx::postgres::PgRow) -> Value {
    json!({
"id":r.get::<String,_>("id"),"name":r.get::<String,_>("name"),"description":r.get::<Option<String>,_>("description"),"color":r.get::<String,_>("color"),"timezone":r.get::<String,_>("timezone"),"isDefault":r.get::<bool,_>("isDefault"),"isVisible":r.get::<bool,_>("isVisible"),"ownerId":r.get::<String,_>("ownerId"),"provider":r.get::<String,_>("provider"),"remoteId":r.get::<Option<String>,_>("remoteId"),"remoteUrl":r.get::<Option<String>,_>("remoteUrl"),"syncToken":r.get::<Option<String>,_>("syncToken"),"ctag":r.get::<Option<String>,_>("ctag"),"lastSyncAt":r.get::<Option<String>,_>("lastSyncAt"),"syncError":r.get::<Option<String>,_>("syncError"),"createdAt":r.get::<String,_>("createdAt"),"updatedAt":r.get::<String,_>("updatedAt")})
}
fn event_json(r: &sqlx::postgres::PgRow) -> Value {
    let alarms: Value =
        serde_json::from_str(r.get::<String, _>("alarms").as_str()).unwrap_or(json!([]));
    let attendees: Value =
        serde_json::from_str(r.get::<String, _>("attendees").as_str()).unwrap_or(json!([]));
    json!({"id":r.get::<String,_>("id"),"calendarId":r.get::<String,_>("calendarId"),"uid":r.get::<String,_>("uid"),"etag":r.get::<Option<String>,_>("etag"),"remoteHref":r.get::<Option<String>,_>("remoteHref"),"title":r.get::<String,_>("title"),"description":r.get::<Option<String>,_>("description"),"location":r.get::<Option<String>,_>("location"),"startAt":r.get::<String,_>("startAt"),"endAt":r.get::<Option<String>,_>("endAt"),"allDay":r.get::<bool,_>("allDay"),"rrule":r.get::<Option<String>,_>("rrule"),"alarms":alarms,"attendees":attendees,"status":r.get::<String,_>("status"),"createdAt":r.get::<String,_>("createdAt"),"updatedAt":r.get::<String,_>("updatedAt")})
}

#[utoipa::path(get,path="/api/calendars",tag="calendar",security(("ravaa_session"=[])),responses((status=200,description="Daftar kalender",body=Value)))]
pub async fn calendars_get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> ApiResult<Json<Value>> {
    let rows = sqlx::query(
        "SELECT * FROM \"Calendar\" WHERE \"ownerId\"=$1 ORDER BY \"isDefault\" DESC, \"name\" ASC",
    )
    .bind(&user.id)
    .fetch_all(&state.db)
    .await
    .map_err(ApiError::Sqlx)?;
    Ok(Json(
        json!({"success":true,"data":{"calendars":rows.iter().map(calendar_json).collect::<Vec<_>>()}}),
    ))
}

#[utoipa::path(post,path="/api/calendars",tag="calendar",security(("ravaa_session"=[])),request_body=Value,responses((status=200,description="Kalender dibuat",body=Value),(status=400,description="Nama kosong",body=Value)))]
pub async fn calendars_post(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    body_bytes: Bytes,
) -> ApiResult<Json<Value>> {
    let body = parse_body(&body_bytes)?;
    let name = body
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if name.is_empty() {
        return Err(ApiError::bad_request("Name required"));
    }
    let color = body
        .get("color")
        .and_then(|v| v.as_str())
        .unwrap_or("#3b82f6");
    let timezone = body
        .get("timezone")
        .and_then(|v| v.as_str())
        .unwrap_or("Asia/Jakarta");
    let description = body.get("description").and_then(|v| v.as_str());
    let now = prisma_now();
    let id = new_id();
    sqlx::query("INSERT INTO \"Calendar\" (\"id\",\"name\",\"description\",\"color\",\"timezone\",\"isDefault\",\"isVisible\",\"ownerId\",\"provider\",\"createdAt\",\"updatedAt\") VALUES ($1,$2,$3,$4,$5,false,true,$6,'local',$7,$7)").bind(&id).bind(&name).bind(description).bind(color).bind(timezone).bind(&user.id).bind(&now).execute(&state.db).await.map_err(ApiError::Sqlx)?;
    let row = sqlx::query("SELECT * FROM \"Calendar\" WHERE \"id\"=$1 AND \"ownerId\"=$2")
        .bind(&id)
        .bind(&user.id)
        .fetch_one(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    Ok(Json(
        json!({"success":true,"data":{"calendar":calendar_json(&row)}}),
    ))
}

#[utoipa::path(patch,path="/api/calendars/{id}",tag="calendar",security(("ravaa_session"=[])),request_body=Value,responses((status=200,description="Diperbarui",body=Value),(status=404,description="Tidak ditemukan",body=Value)))]
pub async fn calendars_patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
    body_bytes: Bytes,
) -> ApiResult<Json<Value>> {
    let body = parse_body(&body_bytes)?;
    let exists = sqlx::query("SELECT \"id\" FROM \"Calendar\" WHERE \"id\"=$1 AND \"ownerId\"=$2")
        .bind(&id)
        .bind(&user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    if exists.is_none() {
        return Err(ApiError::not_found("Calendar not found"));
    }
    let now = prisma_now();
    let name = body.get("name").and_then(|v| v.as_str());
    let description = body.get("description").and_then(|v| v.as_str());
    let color = body.get("color").and_then(|v| v.as_str());
    let timezone = body.get("timezone").and_then(|v| v.as_str());
    let visible = body.get("isVisible").and_then(|v| v.as_bool());
    sqlx::query("UPDATE \"Calendar\" SET \"name\"=COALESCE($1,\"name\"),\"description\"=COALESCE($2,\"description\"),\"color\"=COALESCE($3,\"color\"),\"timezone\"=COALESCE($4,\"timezone\"),\"isVisible\"=COALESCE($5,\"isVisible\"),\"updatedAt\"=$6 WHERE \"id\"=$7 AND \"ownerId\"=$8").bind(name).bind(description).bind(color).bind(timezone).bind(visible).bind(&now).bind(&id).bind(&user.id).execute(&state.db).await.map_err(ApiError::Sqlx)?;
    let row = sqlx::query("SELECT * FROM \"Calendar\" WHERE \"id\"=$1 AND \"ownerId\"=$2")
        .bind(&id)
        .bind(&user.id)
        .fetch_one(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    Ok(Json(
        json!({"success":true,"data":{"calendar":calendar_json(&row)}}),
    ))
}

#[utoipa::path(delete,path="/api/calendars/{id}",tag="calendar",security(("ravaa_session"=[])),responses((status=200,description="Dihapus",body=Value),(status=404,description="Tidak ditemukan",body=Value)))]
pub async fn calendars_delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let r = sqlx::query("DELETE FROM \"Calendar\" WHERE \"id\"=$1 AND \"ownerId\"=$2")
        .bind(&id)
        .bind(&user.id)
        .execute(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found("Calendar not found"));
    }
    Ok(Json(json!({"success":true,"data":{"deleted":true}})))
}

#[utoipa::path(get,path="/api/calendar-events",tag="calendar",security(("ravaa_session"=[])),params(("calendarId"=Option<String>,Query),("from"=Option<String>,Query),("to"=Option<String>,Query)),responses((status=200,description="Event",body=Value)))]
pub async fn events_get(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Query(q): Query<RangeQuery>,
) -> ApiResult<Json<Value>> {
    let mut sql=String::from("SELECT e.* FROM \"CalendarEvent\" e JOIN \"Calendar\" c ON c.\"id\"=e.\"calendarId\" WHERE c.\"ownerId\"=$1");
    let mut n = 1;
    let mut vals: Vec<String> = vec![user.id.clone()];
    if let Some(cid) = &q.calendar_id {
        n += 1;
        sql.push_str(&format!(" AND e.\"calendarId\"=${n}"));
        vals.push(cid.clone());
    }
    // Kedua parameter ada → ekspansi recurrence di Rust (lihat calendar.rs).
    let both = q.from.is_some() && q.to.is_some();
    if !both {
        if let Some(from) = &q.from {
            n += 1;
            sql.push_str(&format!(" AND e.\"startAt\" < ${n}"));
            vals.push(from.clone());
        }
        if let Some(to) = &q.to {
            n += 1;
            sql.push_str(&format!(
                " AND (e.\"endAt\" IS NULL OR e.\"endAt\" >= ${n})"
            ));
            vals.push(to.clone());
        }
    }
    sql.push_str(" ORDER BY e.\"startAt\" ASC");
    let mut query = sqlx::query(&sql).bind(&vals[0]);
    for v in &vals[1..] {
        query = query.bind(v);
    }
    let rows = query.fetch_all(&state.db).await.map_err(ApiError::Sqlx)?;
    let mut events: Vec<Value> = rows
        .iter()
        .map(|r| {
            let mut v = event_json(r);
            if let Ok(Some(ics)) = r.try_get::<Option<String>, _>("ics") {
                if let Some(p) = crate::caldav::ics::parse_ics(&ics) {
                    if !p.exdates.is_empty() {
                        v["_exdates"] = json!(p.exdates);
                    }
                    if !p.rdates.is_empty() {
                        v["_rdates"] = json!(p.rdates);
                    }
                }
            }
            v
        })
        .collect();
    if both {
        if let (Some(f), Some(t)) = (&q.from, &q.to) {
            if let Some((w0, w1)) = crate::caldav::rrule::parse_window(f, t) {
                events = crate::caldav::rrule::expand_event_values(events, w0, w1);
            }
        }
    }
    Ok(Json(json!({"success":true,"data":{"events":events}})))
}

#[utoipa::path(post,path="/api/calendar-events",tag="calendar",security(("ravaa_session"=[])),request_body=Value,responses((status=200,description="Event dibuat",body=Value),(status=400,description="Tidak valid",body=Value),(status=404,description="Kalender tidak ditemukan",body=Value)))]
pub async fn events_post(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    body_bytes: Bytes,
) -> ApiResult<Json<Value>> {
    let body = parse_body(&body_bytes)?;
    let mut cid = body
        .get("calendarId")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let title = body
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if title.is_empty() {
        return Err(ApiError::bad_request("Title required"));
    }
    if cid.is_empty() {
        let row=sqlx::query("SELECT \"id\" FROM \"Calendar\" WHERE \"ownerId\"=$1 ORDER BY \"isDefault\" DESC LIMIT 1").bind(&user.id).fetch_optional(&state.db).await.map_err(ApiError::Sqlx)?;
        if let Some(row) = row {
            cid = row.get::<String, _>("id");
        }
    }
    let exists = sqlx::query("SELECT \"id\", \"provider\", \"remoteId\" FROM \"Calendar\" WHERE \"id\"=$1 AND \"ownerId\"=$2")
        .bind(&cid)
        .bind(&user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    let mut google_remote: Option<String> = None;
    if let Some(ref erow) = exists {
        if erow.get::<String, _>("provider") == "google" {
            google_remote = erow
                .get::<Option<String>, _>("remoteId")
                .filter(|s| !s.is_empty());
        }
    }
    if exists.is_none() {
        let now = prisma_now();
        cid = new_id();
        sqlx::query("INSERT INTO \"Calendar\" (\"id\",\"name\",\"description\",\"color\",\"timezone\",\"isDefault\",\"isVisible\",\"ownerId\",\"provider\",\"createdAt\",\"updatedAt\") VALUES ($1,'Kalender Saya',NULL,'#3b82f6','Asia/Jakarta',true,true,$2,'local',$3,$3)").bind(&cid).bind(&user.id).bind(&now).execute(&state.db).await.map_err(ApiError::Sqlx)?;
    }
    let start = parse_datetime(body.get("startAt"), "startAt")?
        .ok_or_else(|| ApiError::bad_request("startAt required"))?;
    let end = parse_datetime(body.get("endAt"), "endAt")?;
    if let Some(end) = end {
        if end < start {
            return Err(ApiError::bad_request("endAt must not precede startAt"));
        }
    }
    let description = body.get("description").and_then(|v| v.as_str());
    let location = body.get("location").and_then(|v| v.as_str());
    let all_day = body
        .get("allDay")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let rrule = body.get("rrule").and_then(|v| v.as_str());
    let alarms = serde_json::to_string(body.get("alarms").unwrap_or(&json!([])))
        .unwrap_or_else(|_| "[]".into());
    let attendees = serde_json::to_string(body.get("attendees").unwrap_or(&json!([])))
        .unwrap_or_else(|_| "[]".into());
    let status = body
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("CONFIRMED");
    let now = prisma_now();
    let id = new_id();
    let uid = format!("{}@ravaa-drive", id);
    sqlx::query("INSERT INTO \"CalendarEvent\" (\"id\",\"calendarId\",\"uid\",\"etag\",\"remoteHref\",\"title\",\"description\",\"location\",\"startAt\",\"endAt\",\"allDay\",\"rrule\",\"alarms\",\"attendees\",\"status\",\"createdAt\",\"updatedAt\") VALUES ($1,$2,$3,NULL,NULL,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$14)").bind(&id).bind(&cid).bind(&uid).bind(&title).bind(description).bind(location).bind(start.to_rfc3339()).bind(end.map(|d|d.to_rfc3339())).bind(all_day).bind(rrule).bind(&alarms).bind(&attendees).bind(status).bind(&now).execute(&state.db).await.map_err(ApiError::Sqlx)?;
    // Push ke Google bila kalendernya Google (best-effort, lihat calendar.rs).
    if let Some(remote_id) = &google_remote {
        let fields = crate::google_calendar::GoogleEventFields {
            title: title.clone(),
            description: description.map(|s| s.to_string()),
            location: location.map(|s| s.to_string()),
            start_at: start.to_rfc3339(),
            end_at: end.map(|d| d.to_rfc3339()),
            all_day,
            rrule: rrule.map(|s| s.to_string()),
            alarms_minutes: crate::google_calendar::alarms_minutes_from_json(&alarms),
        };
        match crate::google_calendar::push_event_upsert(&state, &user.id, remote_id, None, &fields)
            .await
        {
            Ok((gid, etag, href)) => {
                let _ = sqlx::query("UPDATE \"CalendarEvent\" SET \"uid\"=$1,\"etag\"=$2,\"remoteHref\"=$3 WHERE \"id\"=$4")
                    .bind(&gid).bind(&etag).bind(&href).bind(&id)
                    .execute(&state.db).await;
            }
            Err(e) => {
                tracing::warn!(error = %e, event_id = %id, "push event ke Google gagal (lokal tetap tersimpan)")
            }
        }
    }
    let row = sqlx::query("SELECT * FROM \"CalendarEvent\" WHERE \"id\"=$1")
        .bind(&id)
        .fetch_one(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    Ok(Json(
        json!({"success":true,"data":{"event":event_json(&row)}}),
    ))
}

#[utoipa::path(patch,path="/api/calendar-events/{id}",tag="calendar",security(("ravaa_session"=[])),request_body=Value,responses((status=200,description="Diperbarui",body=Value),(status=404,description="Tidak ditemukan",body=Value)))]
pub async fn events_patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
    body_bytes: Bytes,
) -> ApiResult<Json<Value>> {
    let body = parse_body(&body_bytes)?;
    let owned=sqlx::query("SELECT e.\"id\" FROM \"CalendarEvent\" e JOIN \"Calendar\" c ON c.\"id\"=e.\"calendarId\" WHERE e.\"id\"=$1 AND c.\"ownerId\"=$2").bind(&id).bind(&user.id).fetch_optional(&state.db).await.map_err(ApiError::Sqlx)?;
    if owned.is_none() {
        return Err(ApiError::not_found("Event not found"));
    }
    let title = body.get("title").and_then(|v| v.as_str());
    let description = body.get("description").and_then(|v| v.as_str());
    let location = body.get("location").and_then(|v| v.as_str());
    let all_day = body.get("allDay").and_then(|v| v.as_bool());
    let rrule = body.get("rrule").and_then(|v| v.as_str());
    let status = body.get("status").and_then(|v| v.as_str());
    let start = parse_datetime(body.get("startAt"), "startAt")?.map(|d| d.to_rfc3339());
    let end = parse_datetime(body.get("endAt"), "endAt")?.map(|d| d.to_rfc3339());
    let alarms = body
        .get("alarms")
        .map(|v| serde_json::to_string(v).unwrap_or_else(|_| "[]".into()));
    let attendees = body
        .get("attendees")
        .map(|v| serde_json::to_string(v).unwrap_or_else(|_| "[]".into()));
    let now = prisma_now();
    sqlx::query("UPDATE \"CalendarEvent\" SET \"title\"=COALESCE($1,\"title\"),\"description\"=COALESCE($2,\"description\"),\"location\"=COALESCE($3,\"location\"),\"startAt\"=COALESCE($4,\"startAt\"),\"endAt\"=COALESCE($5,\"endAt\"),\"allDay\"=COALESCE($6,\"allDay\"),\"rrule\"=COALESCE($7,\"rrule\"),\"alarms\"=COALESCE($8,\"alarms\"),\"attendees\"=COALESCE($9,\"attendees\"),\"status\"=COALESCE($10,\"status\"),\"updatedAt\"=$11 WHERE \"id\"=$12").bind(title).bind(description).bind(location).bind(start).bind(end).bind(all_day).bind(rrule).bind(alarms).bind(attendees).bind(status).bind(&now).bind(&id).execute(&state.db).await.map_err(ApiError::Sqlx)?;
    let mut row = sqlx::query("SELECT * FROM \"CalendarEvent\" WHERE \"id\"=$1")
        .bind(&id)
        .fetch_one(&state.db)
        .await
        .map_err(ApiError::Sqlx)?;
    // Push ke Google dari nilai final baris (best-effort, lihat calendar.rs).
    let cal_id: String = row.get("calendarId");
    if let Some(remote_id) =
        crate::google_calendar::google_remote_id(&state, &user.id, &cal_id).await
    {
        let old_uid: String = row.get("uid");
        let existing_gid = (!old_uid.ends_with("@ravaa-drive")).then_some(old_uid.as_str());
        let fields = crate::google_calendar::GoogleEventFields {
            title: row.get::<String, _>("title"),
            description: row.get::<Option<String>, _>("description"),
            location: row.get::<Option<String>, _>("location"),
            start_at: row
                .get::<chrono::DateTime<chrono::Utc>, _>("startAt")
                .to_rfc3339(),
            end_at: row
                .get::<Option<chrono::DateTime<chrono::Utc>>, _>("endAt")
                .map(|d| d.to_rfc3339()),
            all_day: row.get::<bool, _>("allDay"),
            rrule: row.get::<Option<String>, _>("rrule"),
            alarms_minutes: crate::google_calendar::alarms_minutes_from_json(
                &row.get::<String, _>("alarms"),
            ),
        };
        match crate::google_calendar::push_event_upsert(
            &state,
            &user.id,
            &remote_id,
            existing_gid,
            &fields,
        )
        .await
        {
            Ok((gid, etag, href)) => {
                let _ = sqlx::query(
                    "UPDATE \"CalendarEvent\" SET \"uid\"=$1,\"etag\"=$2,\"remoteHref\"=$3 WHERE \"id\"=$4",
                )
                .bind(&gid)
                .bind(&etag)
                .bind(&href)
                .bind(&id)
                .execute(&state.db)
                .await;
                row = sqlx::query("SELECT * FROM \"CalendarEvent\" WHERE \"id\"=$1")
                    .bind(&id)
                    .fetch_one(&state.db)
                    .await
                    .map_err(ApiError::Sqlx)?;
            }
            Err(e) => {
                tracing::warn!(error = %e, event_id = %id, "push update ke Google gagal (lokal tetap tersimpan)")
            }
        }
    }
    Ok(Json(
        json!({"success":true,"data":{"event":event_json(&row)}}),
    ))
}

#[utoipa::path(delete,path="/api/calendar-events/{id}",tag="calendar",security(("ravaa_session"=[])),responses((status=200,description="Dihapus",body=Value),(status=404,description="Tidak ditemukan",body=Value)))]
pub async fn events_delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    // Muat dulu untuk push-delete ke Google (best-effort, lihat calendar.rs).
    let existing = sqlx::query("SELECT e.* FROM \"CalendarEvent\" e JOIN \"Calendar\" c ON c.\"id\"=e.\"calendarId\" WHERE e.\"id\"=$1 AND c.\"ownerId\"=$2")
        .bind(&id).bind(&user.id).fetch_optional(&state.db).await.map_err(ApiError::Sqlx)?;
    let Some(existing) = existing else {
        return Err(ApiError::not_found("Event not found"));
    };
    let cal_id: String = existing.get("calendarId");
    let uid: String = existing.get("uid");
    if !uid.ends_with("@ravaa-drive") {
        if let Some(remote_id) =
            crate::google_calendar::google_remote_id(&state, &user.id, &cal_id).await
        {
            if let Err(e) =
                crate::google_calendar::push_event_delete(&state, &user.id, &remote_id, &uid).await
            {
                tracing::warn!(error = %e, event_id = %id, "push delete ke Google gagal (lokal tetap dihapus)");
            }
        }
    }
    let r=sqlx::query("DELETE FROM \"CalendarEvent\" WHERE \"id\"=$1 AND \"calendarId\" IN (SELECT \"id\" FROM \"Calendar\" WHERE \"ownerId\"=$2)").bind(&id).bind(&user.id).execute(&state.db).await.map_err(ApiError::Sqlx)?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found("Event not found"));
    }
    Ok(Json(json!({"success":true,"data":{"deleted":true}})))
}
