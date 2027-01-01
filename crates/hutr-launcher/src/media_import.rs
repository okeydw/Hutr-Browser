use crate::api::{authorized, App};
use anyhow::{ensure, Context, Result};
use axum::{
    body::Body,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

const INPUT_LIMIT: usize = 512 * 1024 * 1024;
pub(crate) const OUTPUT_LIMIT: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Camera,
    Microphone,
}

#[derive(Deserialize)]
pub struct Import {
    kind: Kind,
    format: String,
    track: Option<u32>,
}

pub async fn handle(
    State(app): State<App>,
    headers: HeaderMap,
    Query(import): Query<Import>,
    body: Body,
) -> Response {
    if !authorized(&app, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(Ok(_slot)) = timeout(Duration::from_secs(10), app.media_slots.acquire()).await else {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error":"Импорт занят. Повторите выбор файла через несколько секунд"})),
        )
            .into_response();
    };
    let media_dir = app.media_dir();
    let _ = std::fs::create_dir_all(&media_dir);
    match timeout(
        Duration::from_secs(300),
        process(&media_dir, import, body),
    )
    .await
    {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(err)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":err.to_string()})),
        )
            .into_response(),
        Err(_) => (
            StatusCode::REQUEST_TIMEOUT,
            Json(json!({"error":"Истекло время импорта медиа"})),
        )
            .into_response(),
    }
}

fn tool(name: &str, variable: &str) -> Result<Command> {
    let executable = if let Some(path) = std::env::var_os(variable) {
        let path = std::path::PathBuf::from(path);
        ensure!(
            path.is_absolute() && path.is_file(),
            "{variable} должен указывать на исполняемый файл"
        );
        path
    } else {
        let binary = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(&binary))
            .find(|path| path.is_file())
            .with_context(|| {
                format!("Установите {name} или укажите его полный путь в {variable}")
            })?
    };
    let mut command = Command::new(executable);
    #[cfg(windows)]
    command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    command
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    Ok(command)
}

async fn process(root: &Path, import: Import, body: Body) -> Result<Value> {
    let demuxer = match import.format.as_str() {
        "mov" | "mp4" | "m4a" => "mov",
        "mp3" => "mp3",
        "wav" => "wav",
        "y4m" => "yuv4mpegpipe",
        _ => anyhow::bail!("Неподдерживаемый формат файла"),
    };
    let work = tempfile::tempdir_in(root)?;
    let input = work.path().join("input");
    let mut file = tokio::fs::File::create(&input).await?;
    let mut chunks = body.into_data_stream();
    let mut total = 0;
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk?;
        ensure!(
            chunk.len() <= INPUT_LIMIT - total,
            "Максимальный размер файла — 512 МиБ"
        );
        total += chunk.len();
        file.write_all(&chunk).await?;
    }
    ensure!(total > 0, "Файл пуст");
    file.flush().await?;
    drop(file);
    let input_args = [
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-max_streams",
        "64",
        "-f",
        demuxer,
    ];
    let mut probe = tool("ffprobe", "HUTR_FFPROBE")?.args(input_args)
        .args(["-show_entries","format=duration:stream=index,codec_type,width,height,sample_rate:stream_disposition=default,attached_pic:stream_tags=language","-of","json","-i"])
        .arg(&input).stdout(Stdio::piped()).spawn().context("Не удалось запустить ffprobe")?;
    let mut metadata = Vec::new();
    const METADATA_LIMIT: u64 = 256 * 1024;
    probe
        .stdout
        .take()
        .context("Нет вывода ffprobe")?
        .take(METADATA_LIMIT + 1)
        .read_to_end(&mut metadata)
        .await?;
    ensure!(
        metadata.len() as u64 <= METADATA_LIMIT,
        "Метаданные дорожек слишком велики"
    );
    ensure!(
        probe.wait().await?.success(),
        "Не удалось открыть выбранный медиафайл"
    );
    let info: Value = serde_json::from_slice(&metadata)?;
    let kind = match import.kind {
        Kind::Camera => "video",
        Kind::Microphone => "audio",
    };
    let tracks: Vec<_> = info["streams"]
        .as_array()
        .context("В файле нет дорожек")?
        .iter()
        .filter(|s| s["codec_type"] == kind && s["disposition"]["attached_pic"] != 1)
        .collect();
    ensure!(
        !tracks.is_empty(),
        "В файле отсутствует дорожка типа {kind}"
    );
    let Some(index) = import.track else {
        return Ok(json!({"tracks":tracks,"duration":info["format"]["duration"]}));
    };
    ensure!(
        tracks
            .iter()
            .any(|s| s["index"].as_u64() == Some(u64::from(index))),
        "Дорожка не подходит для выбранного источника"
    );
    let (ext, encode): (_, &[&str]) = match import.kind {
        Kind::Camera => ("y4m", &["-an","-vf","scale=w='min(iw,1280)':h='min(ih,720)':force_original_aspect_ratio=decrease:force_divisible_by=2,fps=24,format=yuv420p","-f","yuv4mpegpipe"]),
        Kind::Microphone => ("wav", &["-vn","-c:a","pcm_s16le","-ar","48000","-ac","1","-f","wav"]),
    };
    let output = work.path().join("output");
    let status = tool("ffmpeg", "HUTR_FFMPEG")?
        .args(["-nostdin", "-xerror", "-abort_on", "empty_output"])
        .args(input_args)
        .arg("-i")
        .arg(&input)
        .args(["-map", &format!("0:{index}"), "-map_metadata", "-1"])
        .args(encode)
        .arg("-fs")
        .arg((OUTPUT_LIMIT + 16 * 1024 * 1024).to_string())
        .arg(&output)
        .stdout(Stdio::null())
        .status()
        .await
        .context("Не удалось запустить ffmpeg")?;
    ensure!(status.success(), "Ошибка декодирования выбранной дорожки");
    let size = tokio::fs::metadata(&output).await?.len();
    ensure!(
        size > 0 && size < OUTPUT_LIMIT,
        "Результат пуст или превышает ограничение в 2 ГиБ"
    );
    let name = format!("{}.{ext}", uuid::Uuid::new_v4());
    tokio::fs::rename(output, root.join(&name)).await?;
    Ok(json!({"file":name,"bytes":size}))
}
