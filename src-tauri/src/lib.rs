#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
    use chrono::{Datelike, Duration as ChronoDuration, Local, TimeZone};
    use serde::{Deserialize, Serialize};
    use serde_json::Value;
    use std::{
        collections::{BTreeMap, HashMap, HashSet},
        ffi::c_void,
        fs,
        path::PathBuf,
        process::Command,
        ptr,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };
    use tauri::{
        menu::{Menu, MenuItem},
        tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
        Manager, PhysicalPosition, Position, WebviewWindow,
    };

    #[derive(Clone, Debug, Default, Deserialize, Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Provider {
        id: String,
        name: String,
        base_url: String,
        token_protected: String,
        user_id: String,
    }

    #[derive(Clone, Debug, Default, Deserialize, Serialize)]
    #[serde(rename_all = "camelCase")]
    struct StoredConfig {
        #[serde(default, rename = "proxies")]
        providers: Vec<Provider>,
        #[serde(default)]
        selected_proxy_id: String,
        #[serde(default)]
        admin_key_protected: String,
        #[serde(default, rename = "refreshSeconds")]
        refresh_interval_seconds: u64,
        #[serde(default, rename = "autoRefresh")]
        auto_refresh_enabled: bool,
        #[serde(default)]
        autostart: bool,
    }

    #[derive(Clone, Debug, Serialize)]
    #[serde(rename_all = "camelCase")]
    struct ProviderView {
        id: String,
        name: String,
        base_url: String,
        user_id: String,
        token_configured: bool,
    }

    #[derive(Debug, Serialize)]
    #[serde(rename_all = "camelCase")]
    struct AppConfig {
        providers: Vec<ProviderView>,
        selected_provider_id: String,
        admin_key_configured: bool,
        refresh_interval_seconds: u64,
        auto_refresh_enabled: bool,
        autostart: bool,
        config_path: String,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct ProviderInput {
        id: String,
        name: String,
        base_url: String,
        user_id: String,
        token: Option<String>,
        #[serde(default)]
        clear_token: bool,
    }

    #[derive(Debug, Serialize)]
    #[serde(rename_all = "camelCase")]
    struct BalanceResult {
        is_available: bool,
        currency: String,
        total_balance: String,
        granted_balance: String,
        topped_up_balance: String,
    }

    #[derive(Clone, Debug, Default, Serialize)]
    #[serde(rename_all = "camelCase")]
    struct UsageModelSummary {
        key: String,
        name: String,
        total_tokens: u64,
        request_count: u64,
        cache_hit_tokens: u64,
        cache_miss_tokens: u64,
        response_tokens: u64,
        cost: f64,
    }

    #[derive(Clone, Debug, Default, Serialize)]
    #[serde(rename_all = "camelCase")]
    struct UsageDaySummary {
        date: String,
        flash_tokens: u64,
        flash_cache_hit: u64,
        flash_cache_miss: u64,
        flash_response: u64,
        pro_tokens: u64,
        pro_cache_hit: u64,
        pro_cache_miss: u64,
        pro_response: u64,
        other_cache_hit: u64,
        other_cache_miss: u64,
        other_response: u64,
        total_tokens: u64,
        total_cost: f64,
    }

    #[derive(Debug, Serialize)]
    #[serde(rename_all = "camelCase")]
    struct UsageResult {
        models: Vec<UsageModelSummary>,
        days: Vec<UsageDaySummary>,
        month_cost: f64,
    }

    #[derive(Clone, Debug, Default)]
    struct Aggregate {
        input: u64,
        cached: u64,
        output: u64,
        requests: u64,
        cost: f64,
    }

    #[derive(Clone, Debug, Default)]
    struct DayAggregate {
        models: HashMap<String, Aggregate>,
        cost: f64,
    }

    #[repr(C)]
    struct DataBlob {
        size: u32,
        data: *mut u8,
    }

    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            input: *const DataBlob,
            description: *const u16,
            entropy: *const DataBlob,
            reserved: *mut c_void,
            prompt: *const c_void,
            flags: u32,
            output: *mut DataBlob,
        ) -> i32;
        fn CryptUnprotectData(
            input: *const DataBlob,
            description: *mut *mut u16,
            entropy: *const DataBlob,
            reserved: *mut c_void,
            prompt: *const c_void,
            flags: u32,
            output: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    fn config_path() -> Result<PathBuf, String> {
        let local = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA 不可用")?;
        Ok(PathBuf::from(local).join("TokenMonitor").join("settings.json"))
    }

    fn new_id() -> String {
        format!(
            "relay-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        )
    }

    fn normalize_config(mut config: StoredConfig) -> StoredConfig {
        if config.providers.is_empty() {
            config.providers.push(Provider {
                id: new_id(),
                name: "中转 1".into(),
                ..Provider::default()
            });
        }
        for (index, provider) in config.providers.iter_mut().enumerate() {
            if provider.id.trim().is_empty() {
                provider.id = new_id();
            }
            if provider.name.trim().is_empty() {
                provider.name = format!("中转 {}", index + 1);
            }
            provider.base_url = provider.base_url.trim().trim_end_matches('/').to_string();
            provider.user_id = provider.user_id.trim().to_string();
        }
        if !config
            .providers
            .iter()
            .any(|item| item.id == config.selected_proxy_id)
        {
            config.selected_proxy_id = config.providers[0].id.clone();
        }
        config.refresh_interval_seconds = match config.refresh_interval_seconds {
            10 | 15 | 60 | 180 => config.refresh_interval_seconds,
            _ => 15,
        };
        config
    }

    fn read_stored_config() -> Result<StoredConfig, String> {
        let path = config_path()?;
        if !path.exists() {
            return Ok(normalize_config(StoredConfig::default()));
        }
        let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
        let config = serde_json::from_str(&text).unwrap_or_default();
        Ok(normalize_config(config))
    }

    fn write_stored_config(config: &StoredConfig) -> Result<(), String> {
        let path = config_path()?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let text = serde_json::to_string_pretty(&normalize_config(config.clone()))
            .map_err(|error| error.to_string())?;
        fs::write(path, text).map_err(|error| error.to_string())
    }

    fn crypt(input: &[u8], protect: bool) -> Result<Vec<u8>, String> {
        if input.is_empty() {
            return Ok(Vec::new());
        }
        let source = DataBlob {
            size: input.len() as u32,
            data: input.as_ptr() as *mut u8,
        };
        let mut output = DataBlob {
            size: 0,
            data: ptr::null_mut(),
        };
        let ok = unsafe {
            if protect {
                CryptProtectData(
                    &source,
                    ptr::null(),
                    ptr::null(),
                    ptr::null_mut(),
                    ptr::null(),
                    1,
                    &mut output,
                )
            } else {
                CryptUnprotectData(
                    &source,
                    ptr::null_mut(),
                    ptr::null(),
                    ptr::null_mut(),
                    ptr::null(),
                    1,
                    &mut output,
                )
            }
        };
        if ok == 0 {
            return Err(format!("Windows 密钥加解密失败：{}", std::io::Error::last_os_error()));
        }
        let bytes = unsafe { std::slice::from_raw_parts(output.data, output.size as usize).to_vec() };
        unsafe {
            LocalFree(output.data as *mut c_void);
        }
        Ok(bytes)
    }

    fn protect_secret(value: &str) -> Result<String, String> {
        Ok(BASE64.encode(crypt(value.as_bytes(), true)?))
    }

    fn unprotect_secret(value: &str) -> Result<String, String> {
        if value.trim().is_empty() {
            return Ok(String::new());
        }
        let encrypted = BASE64.decode(value).map_err(|error| format!("密钥格式错误：{error}"))?;
        String::from_utf8(crypt(&encrypted, false)?).map_err(|error| format!("密钥编码错误：{error}"))
    }

    fn to_app_config(config: StoredConfig) -> Result<AppConfig, String> {
        Ok(AppConfig {
            providers: config
                .providers
                .iter()
                .map(|item| ProviderView {
                    id: item.id.clone(),
                    name: item.name.clone(),
                    base_url: item.base_url.clone(),
                    user_id: item.user_id.clone(),
                    token_configured: !item.token_protected.is_empty(),
                })
                .collect(),
            selected_provider_id: config.selected_proxy_id,
            admin_key_configured: !config.admin_key_protected.is_empty(),
            refresh_interval_seconds: config.refresh_interval_seconds,
            auto_refresh_enabled: config.auto_refresh_enabled,
            autostart: config.autostart,
            config_path: config_path()?.to_string_lossy().to_string(),
        })
    }

    fn active_provider(config: &StoredConfig) -> Result<(Provider, String), String> {
        let provider = config
            .providers
            .iter()
            .find(|item| item.id == config.selected_proxy_id)
            .or_else(|| config.providers.first())
            .cloned()
            .ok_or("未配置中转")?;
        if provider.base_url.is_empty() || provider.token_protected.is_empty() {
            return Err("未配置中转地址或访问令牌".into());
        }
        let token = unprotect_secret(&provider.token_protected)?;
        if token.is_empty() {
            return Err("访问令牌无法解密，请在设置中重新输入".into());
        }
        Ok((provider, token))
    }

    fn position_near_tray(window: &WebviewWindow) -> tauri::Result<()> {
        let cursor = window.cursor_position()?;
        let monitor = window
            .monitor_from_point(cursor.x, cursor.y)?
            .or(window.current_monitor()?)
            .or(window.primary_monitor()?)
            .ok_or(tauri::Error::WindowNotFound)?;
        let area = monitor.work_area();
        let scale = monitor.scale_factor();
        let size = window.outer_size()?;
        let margin = (12.0 * scale).round() as i32;
        let x = area.position.x + area.size.width as i32 - size.width as i32 - margin;
        let y = area.position.y + area.size.height as i32 - size.height as i32 - margin;
        window.set_position(Position::Physical(PhysicalPosition::new(
            x.max(area.position.x),
            y.max(area.position.y),
        )))
    }

    fn show_main_window(window: &WebviewWindow) {
        let _ = position_near_tray(window);
        let _ = window.show();
        let _ = window.set_focus();
    }

    #[tauri::command]
    fn hide_main_window(window: WebviewWindow) -> Result<(), String> {
        window.hide().map_err(|error| error.to_string())
    }

    #[tauri::command]
    fn get_app_config() -> Result<AppConfig, String> {
        to_app_config(read_stored_config()?)
    }

    #[tauri::command]
    fn select_provider(provider_id: String) -> Result<AppConfig, String> {
        let mut config = read_stored_config()?;
        if !config.providers.iter().any(|item| item.id == provider_id) {
            return Err("中转不存在".into());
        }
        config.selected_proxy_id = provider_id;
        write_stored_config(&config)?;
        to_app_config(config)
    }

    #[tauri::command]
    fn save_providers(
        providers: Vec<ProviderInput>,
        selected_provider_id: String,
        admin_key: Option<String>,
        clear_admin_key: bool,
    ) -> Result<AppConfig, String> {
        if providers.is_empty() {
            return Err("至少保留一个中转".into());
        }
        let mut config = read_stored_config()?;
        let old: HashMap<String, String> = config
            .providers
            .iter()
            .map(|item| (item.id.clone(), item.token_protected.clone()))
            .collect();
        let mut next = Vec::new();
        for item in providers {
            let name = item.name.trim();
            let base_url = item.base_url.trim().trim_end_matches('/');
            if name.is_empty() {
                return Err("中转名称不能为空".into());
            }
            let parsed = reqwest::Url::parse(base_url).map_err(|_| format!("{name} 的地址无效"))?;
            if parsed.scheme() != "http" && parsed.scheme() != "https" {
                return Err(format!("{name} 的地址必须以 http:// 或 https:// 开头"));
            }
            let token_protected = if item.clear_token {
                String::new()
            } else if let Some(token) = item.token.filter(|value| !value.trim().is_empty()) {
                protect_secret(token.trim())?
            } else {
                old.get(&item.id).cloned().unwrap_or_default()
            };
            next.push(Provider {
                id: if item.id.trim().is_empty() { new_id() } else { item.id },
                name: name.to_string(),
                base_url: base_url.to_string(),
                token_protected,
                user_id: item.user_id.trim().to_string(),
            });
        }
        config.providers = next;
        config.selected_proxy_id = selected_provider_id;
        if clear_admin_key {
            config.admin_key_protected.clear();
        } else if let Some(value) = admin_key.filter(|value| !value.trim().is_empty()) {
            config.admin_key_protected = protect_secret(value.trim())?;
        }
        config = normalize_config(config);
        write_stored_config(&config)?;
        to_app_config(config)
    }

    #[tauri::command]
    fn save_refresh_interval(refresh_interval_seconds: u64) -> Result<AppConfig, String> {
        let mut config = read_stored_config()?;
        config.refresh_interval_seconds = refresh_interval_seconds;
        config = normalize_config(config);
        write_stored_config(&config)?;
        to_app_config(config)
    }

    #[tauri::command]
    fn save_auto_refresh_enabled(auto_refresh_enabled: bool) -> Result<AppConfig, String> {
        let mut config = read_stored_config()?;
        config.auto_refresh_enabled = auto_refresh_enabled;
        write_stored_config(&config)?;
        to_app_config(config)
    }

    fn apply_autostart(enabled: bool) -> Result<(), String> {
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let name = "TokenMonitor";
        let status = if enabled {
            let exe = std::env::current_exe().map_err(|error| error.to_string())?;
            Command::new("reg")
                .args(["add", key, "/v", name, "/t", "REG_SZ", "/d"])
                .arg(format!("\"{}\"", exe.to_string_lossy()))
                .args(["/f"])
                .status()
        } else {
            Command::new("reg").args(["delete", key, "/v", name, "/f"]).status()
        }
        .map_err(|error| format!("修改开机自启失败：{error}"))?;
        if enabled && !status.success() {
            return Err("修改开机自启失败".into());
        }
        Ok(())
    }

    #[tauri::command]
    fn save_autostart(autostart: bool) -> Result<AppConfig, String> {
        apply_autostart(autostart)?;
        let mut config = read_stored_config()?;
        config.autostart = autostart;
        write_stored_config(&config)?;
        to_app_config(config)
    }

    async fn get_json(
        client: &reqwest::Client,
        url: &str,
        token: &str,
        user_id: &str,
    ) -> Result<Value, String> {
        let mut request = client
            .get(url)
            .bearer_auth(token)
            .header("User-Agent", "TokenMonitor/3.0")
            .timeout(Duration::from_secs(30));
        if !user_id.is_empty() {
            request = request.header("New-Api-User", user_id);
        }
        let response = request.send().await.map_err(|error| format!("网络请求失败：{error}"))?;
        let status = response.status();
        let text = response.text().await.map_err(|error| error.to_string())?;
        if !status.is_success() {
            return Err(format!("HTTP {}：{}", status.as_u16(), text.chars().take(120).collect::<String>()));
        }
        serde_json::from_str(&text).map_err(|error| format!("响应解析失败：{error}"))
    }

    fn number(value: Option<&Value>) -> f64 {
        match value {
            Some(Value::Number(value)) => value.as_f64().unwrap_or(0.0),
            Some(Value::String(value)) => value.parse().unwrap_or(0.0),
            _ => 0.0,
        }
    }

    fn text(value: Option<&Value>) -> String {
        value.and_then(Value::as_str).unwrap_or_default().to_string()
    }

    fn first_number(value: &Value, keys: &[&str]) -> u64 {
        keys.iter()
            .map(|key| number(value.get(*key)).round().max(0.0) as u64)
            .find(|value| *value > 0)
            .unwrap_or(0)
    }

    fn cached_tokens(value: &Value, depth: usize) -> u64 {
        if depth > 7 {
            return 0;
        }
        if let Value::Object(map) = value {
            let direct = first_number(
                value,
                &[
                    "cache_read_tokens",
                    "cached_tokens",
                    "cache_tokens",
                    "cache_read_input_tokens",
                    "input_cached_tokens",
                ],
            );
            if direct > 0 {
                return direct;
            }
            for child in map.values() {
                let nested = cached_tokens(child, depth + 1);
                if nested > 0 {
                    return nested;
                }
            }
        } else if let Value::Array(items) = value {
            for child in items {
                let nested = cached_tokens(child, depth + 1);
                if nested > 0 {
                    return nested;
                }
            }
        } else if let Value::String(json) = value {
            if json.trim_start().starts_with('{') || json.trim_start().starts_with('[') {
                if let Ok(parsed) = serde_json::from_str::<Value>(json) {
                    return cached_tokens(&parsed, depth + 1);
                }
            }
        }
        0
    }

    #[tauri::command]
    async fn fetch_balance() -> Result<BalanceResult, String> {
        let config = read_stored_config()?;
        let (provider, token) = active_provider(&config)?;
        let client = reqwest::Client::new();
        let json = get_json(
            &client,
            &format!("{}/api/user/self", provider.base_url),
            &token,
            &provider.user_id,
        )
        .await?;
        if json.get("success").and_then(Value::as_bool) == Some(false) {
            return Err(text(json.get("message")));
        }
        let data = json.get("data").ok_or("额度响应缺少 data")?;
        let remaining = number(data.get("quota")) / 500_000.0;
        let used = number(data.get("used_quota")) / 500_000.0;
        Ok(BalanceResult {
            is_available: remaining > 0.0,
            currency: "USD".into(),
            total_balance: format!("{remaining:.2}"),
            granted_balance: format!("{used:.2}"),
            topped_up_balance: format!("{:.2}", remaining + used),
        })
    }

    fn summarize(
        mut models: HashMap<String, Aggregate>,
        days: BTreeMap<String, DayAggregate>,
        month_cost: f64,
    ) -> UsageResult {
        let mut sorted: Vec<(String, Aggregate)> = models.drain().collect();
        sorted.sort_by(|a, b| (b.1.input + b.1.output).cmp(&(a.1.input + a.1.output)));
        let top_names: Vec<String> = sorted.iter().take(2).map(|item| item.0.clone()).collect();
        let model_summaries = sorted
            .into_iter()
            .take(2)
            .enumerate()
            .map(|(index, (name, item))| UsageModelSummary {
                key: if index == 0 { "flash" } else { "pro" }.into(),
                name,
                total_tokens: item.input + item.output,
                request_count: item.requests,
                cache_hit_tokens: item.cached,
                cache_miss_tokens: item.input.saturating_sub(item.cached),
                response_tokens: item.output,
                cost: item.cost,
            })
            .collect();

        let today = Local::now().date_naive();
        let mut summaries = Vec::new();
        for offset in (-6i64)..=0 {
            let date = (today + ChronoDuration::days(offset)).format("%Y-%m-%d").to_string();
            let day = days.get(&date).cloned().unwrap_or_default();
            let first = top_names
                .first()
                .and_then(|name| day.models.get(name))
                .cloned()
                .unwrap_or_default();
            let second = top_names
                .get(1)
                .and_then(|name| day.models.get(name))
                .cloned()
                .unwrap_or_default();
            let mut other = Aggregate::default();
            for (name, item) in &day.models {
                if !top_names.contains(name) {
                    other.input += item.input;
                    other.cached += item.cached;
                    other.output += item.output;
                }
            }
            summaries.push(UsageDaySummary {
                date,
                flash_tokens: first.input + first.output,
                flash_cache_hit: first.cached,
                flash_cache_miss: first.input.saturating_sub(first.cached),
                flash_response: first.output,
                pro_tokens: second.input + second.output,
                pro_cache_hit: second.cached,
                pro_cache_miss: second.input.saturating_sub(second.cached),
                pro_response: second.output,
                other_cache_hit: other.cached,
                other_cache_miss: other.input.saturating_sub(other.cached),
                other_response: other.output,
                total_tokens: day.models.values().map(|item| item.input + item.output).sum(),
                total_cost: day.cost,
            });
        }
        UsageResult {
            models: model_summaries,
            days: summaries,
            month_cost,
        }
    }

    async fn fetch_proxy_usage(provider: &Provider, token: &str) -> Result<UsageResult, String> {
        let now = Local::now();
        let month_start = Local
            .with_ymd_and_hms(now.year(), now.month(), 1, 0, 0, 0)
            .single()
            .ok_or("无法计算月份")?;
        let week_start = Local
            .from_local_datetime(&(now.date_naive() - ChronoDuration::days(6)).and_hms_opt(0, 0, 0).unwrap())
            .single()
            .unwrap_or(month_start);
        let start = month_start.min(week_start).timestamp();
        let end = now.timestamp() + 60;
        let client = reqwest::Client::new();
        let mut seen = HashSet::new();
        let mut models: HashMap<String, Aggregate> = HashMap::new();
        let mut days: BTreeMap<String, DayAggregate> = BTreeMap::new();
        let mut month_cost = 0.0;

        for page in 0..100u32 {
            let url = format!(
                "{}/api/log/self?p={page}&page={}&page_size=1000&type=0&start_timestamp={start}&end_timestamp={end}",
                provider.base_url,
                page + 1
            );
            let root = get_json(&client, &url, token, &provider.user_id).await?;
            if root.get("success").and_then(Value::as_bool) == Some(false) {
                return Err(text(root.get("message")));
            }
            let payload = root.get("data").unwrap_or(&root);
            let total = number(payload.get("total")) as usize;
            let items = payload.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut added = 0usize;
            for (index, item) in items.iter().enumerate() {
                let created_at = number(item.get("created_at")) as i64;
                let mut id = text(item.get("id"));
                if id.is_empty() {
                    id = format!("{created_at}:{page}:{index}");
                }
                if !seen.insert(id) {
                    continue;
                }
                added += 1;
                let mut model = text(item.get("model_name"));
                if model.is_empty() {
                    model = text(item.get("model"));
                }
                let input = first_number(item, &["prompt_tokens", "input_tokens"]);
                let output = first_number(item, &["completion_tokens", "output_tokens"]);
                if model.is_empty() && input + output == 0 {
                    continue;
                }
                if model.is_empty() {
                    model = "未分组模型".into();
                }
                let cached = cached_tokens(item, 0).min(input);
                let cost = number(item.get("quota")) / 500_000.0;
                let aggregate = models.entry(model.clone()).or_default();
                aggregate.input += input;
                aggregate.cached += cached;
                aggregate.output += output;
                aggregate.requests += 1;
                aggregate.cost += cost;

                if let Some(created) = Local.timestamp_opt(created_at, 0).single() {
                    let date = created.format("%Y-%m-%d").to_string();
                    let day = days.entry(date).or_default();
                    let item = day.models.entry(model).or_default();
                    item.input += input;
                    item.cached += cached;
                    item.output += output;
                    day.cost += cost;
                    if created.year() == now.year() && created.month() == now.month() {
                        month_cost += cost;
                    }
                }
            }
            if added == 0 || (total > 0 && seen.len() >= total) {
                break;
            }
        }
        Ok(summarize(models, days, month_cost))
    }

    async fn fetch_openai_usage(admin_key: &str) -> Result<UsageResult, String> {
        let now = Local::now();
        let month_start = Local
            .with_ymd_and_hms(now.year(), now.month(), 1, 0, 0, 0)
            .single()
            .ok_or("无法计算月份")?;
        let week_start = Local
            .from_local_datetime(&(now.date_naive() - ChronoDuration::days(6)).and_hms_opt(0, 0, 0).unwrap())
            .single()
            .unwrap_or(month_start);
        let usage_start = month_start.min(week_start).timestamp();
        let client = reqwest::Client::new();
        let request = |url: String| {
            client
                .get(url)
                .bearer_auth(admin_key)
                .header("User-Agent", "TokenMonitor/3.0")
                .timeout(Duration::from_secs(30))
        };
        let usage_response = request(format!(
            "https://api.openai.com/v1/organization/usage/completions?start_time={usage_start}&bucket_width=1d&limit=40&group_by=model"
        ))
        .send()
        .await
        .map_err(|error| format!("OpenAI Usage 请求失败：{error}"))?;
        if !usage_response.status().is_success() {
            return Err(format!("OpenAI Usage API：HTTP {}", usage_response.status().as_u16()));
        }
        let usage: Value = usage_response.json().await.map_err(|error| format!("OpenAI Usage 解析失败：{error}"))?;
        let mut models: HashMap<String, Aggregate> = HashMap::new();
        let mut days: BTreeMap<String, DayAggregate> = BTreeMap::new();
        for bucket in usage.get("data").and_then(Value::as_array).cloned().unwrap_or_default() {
            let timestamp = number(bucket.get("start_time")) as i64;
            let date = Local
                .timestamp_opt(timestamp, 0)
                .single()
                .map(|value| value.format("%Y-%m-%d").to_string())
                .unwrap_or_default();
            for result in bucket.get("results").and_then(Value::as_array).cloned().unwrap_or_default() {
                let mut name = text(result.get("model"));
                if name.is_empty() {
                    name = "未分组模型".into();
                }
                let input = first_number(&result, &["input_tokens"]);
                let cached = first_number(&result, &["input_cached_tokens", "cached_tokens"]).min(input);
                let output = first_number(&result, &["output_tokens"]);
                let requests = first_number(&result, &["num_model_requests"]);
                let aggregate = models.entry(name.clone()).or_default();
                aggregate.input += input;
                aggregate.cached += cached;
                aggregate.output += output;
                aggregate.requests += requests;
                if !date.is_empty() {
                    let day = days.entry(date.clone()).or_default();
                    let item = day.models.entry(name).or_default();
                    item.input += input;
                    item.cached += cached;
                    item.output += output;
                }
            }
        }

        let costs_response = request(format!(
            "https://api.openai.com/v1/organization/costs?start_time={}&bucket_width=1d&limit={}",
            month_start.timestamp(),
            now.day().max(1)
        ))
        .send()
        .await
        .map_err(|error| format!("OpenAI Costs 请求失败：{error}"))?;
        let mut month_cost = 0.0;
        if costs_response.status().is_success() {
            let costs: Value = costs_response.json().await.map_err(|error| format!("OpenAI Costs 解析失败：{error}"))?;
            for bucket in costs.get("data").and_then(Value::as_array).cloned().unwrap_or_default() {
                let timestamp = number(bucket.get("start_time")) as i64;
                let date = Local
                    .timestamp_opt(timestamp, 0)
                    .single()
                    .map(|value| value.format("%Y-%m-%d").to_string())
                    .unwrap_or_default();
                let cost: f64 = bucket
                    .get("results")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|result| number(result.get("amount").and_then(|amount| amount.get("value"))))
                    .sum();
                month_cost += cost;
                if !date.is_empty() {
                    days.entry(date).or_default().cost += cost;
                }
            }
        }
        Ok(summarize(models, days, month_cost))
    }

    #[tauri::command]
    async fn fetch_usage() -> Result<UsageResult, String> {
        let config = read_stored_config()?;
        let (provider, token) = active_provider(&config)?;
        match fetch_proxy_usage(&provider, &token).await {
            Ok(usage) => Ok(usage),
            Err(proxy_error) => {
                if config.admin_key_protected.is_empty() {
                    return Err(proxy_error);
                }
                let admin_key = unprotect_secret(&config.admin_key_protected)?;
                fetch_openai_usage(&admin_key)
                    .await
                    .map_err(|openai_error| format!("中转：{proxy_error}；OpenAI：{openai_error}"))
            }
        }
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                show_main_window(&window);
            }
        }))
        .invoke_handler(tauri::generate_handler![
            hide_main_window,
            get_app_config,
            select_provider,
            save_providers,
            save_refresh_interval,
            save_auto_refresh_enabled,
            save_autostart,
            fetch_balance,
            fetch_usage
        ])
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }
            let show_item = MenuItem::with_id(app, "show", "显示 Token Monitor", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &quit_item])?;
            let mut tray = TrayIconBuilder::new()
                .tooltip("Token Monitor")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "show" => {
                        if let Some(window) = app.get_webview_window("main") {
                            show_main_window(&window);
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(window) = app.get_webview_window("main") {
                            if window.is_visible().unwrap_or(false) {
                                let _ = window.hide();
                            } else {
                                show_main_window(&window);
                            }
                        }
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Token Monitor");
}
