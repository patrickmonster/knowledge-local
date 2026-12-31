//! 사용자 정의 메뉴. 앱과 에이전트가 함께 고치므로 목록 전체가 아닌 항목 단위로 저장한다.
use super::*;

const ICONS: [&str; 8] = [
    "folder",
    "users",
    "bug",
    "lightbulb",
    "star",
    "calendar",
    "package",
    "flag",
];

const LAYOUTS: [&str; 6] = ["list", "table", "cards", "progress", "gantt", "calendar"];

fn validate_view(layout: &str, config: &Value, fields: &[Value]) -> Result<()> {
    ensure!(LAYOUTS.contains(&layout), "지원하지 않는 메뉴 화면입니다");
    let config = config.as_object().context("보기 설정은 객체입니다")?;
    for (key, value) in config {
        match key.as_str() {
            "titleField" | "startField" | "endField" | "statusField" | "subtitleField"
            | "groupField" | "filterField" | "sortField" | "parentField" | "dependencyField"
            | "milestoneField" | "progressField" | "assigneeField" | "todoField" | "taskField" => {
                ensure!(
                    value.is_string()
                        && (value == "" || fields.iter().any(|f| f["name"] == *value)),
                    "연결할 필드를 찾을 수 없습니다: {key}"
                );
            }
            "defaultZoom" => ensure!(
                matches!(value.as_str(), Some("day" | "week" | "month")),
                "잘못된 시간 단위입니다"
            ),
            "editable" | "descending" => ensure!(value.is_boolean(), "잘못된 보기 설정: {key}"),
            "filterValue" => ensure!(value.is_string(), "필터 값은 문자열입니다"),
            "order" => ensure!(
                value
                    .as_array()
                    .is_some_and(|ids| ids.iter().all(Value::is_string)),
                "작업 순서는 문서 ID 배열입니다"
            ),
            "colors" => {
                ensure!(
                    value
                        .as_object()
                        .is_some_and(|colors| colors.values().all(|v| v.as_str().is_some_and(
                            |s| s.len() == 7
                                && s.starts_with('#')
                                && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
                        ))),
                    "상태 색상은 #RRGGBB 형식입니다"
                )
            }
            _ => bail!("지원하지 않는 보기 설정: {key}"),
        }
    }
    if matches!(layout, "gantt" | "calendar") {
        let start = config.get("startField").and_then(Value::as_str);
        ensure!(
            start.map_or_else(
                || fields.iter().any(|f| f["type"] == "date"),
                |s| !s.is_empty()
            ),
            "시작일 필드가 필요합니다"
        );
        ensure!(
            start.is_none() || start != config.get("endField").and_then(Value::as_str),
            "시작일과 종료일은 다른 필드를 선택하세요"
        );
    }
    Ok(())
}

fn validate(menu: &Value) -> Result<()> {
    let name = menu["name"].as_str().unwrap_or_default();
    ensure!(!name.trim().is_empty(), "메뉴 이름을 입력해주세요");
    ensure!(
        menu["icon"]
            .as_str()
            .is_some_and(|icon| ICONS.contains(&icon)),
        "지원하지 않는 아이콘입니다: {}",
        ICONS.join(", ")
    );
    ensure!(menu["template"].is_string(), "본문 템플릿은 문자열입니다");
    if let Some(html) = menu.get("html") {
        ensure!(
            html.as_str().is_some_and(|s| s.chars().count() <= 20_000),
            "입력 화면 HTML은 최대 20,000자입니다"
        );
    }
    if let Some(tool) = menu.get("tool") {
        menu_libraries::validate_tool(tool)?;
        ensure!(
            menu["fields"]
                .as_array()
                .is_some_and(|fields| !fields.is_empty()),
            "라이브러리 동작에는 입력 필드가 필요합니다"
        );
        ensure!(
            matches!(
                menu["layout"].as_str(),
                Some("table" | "cards" | "progress" | "gantt" | "calendar")
            ),
            "라이브러리 동작에는 목록 이외의 화면을 선택하세요"
        );
    }
    let layout = menu
        .get("layout")
        .map_or(Some("list"), Value::as_str)
        .context("잘못된 메뉴 화면입니다")?;
    let fields = menu["fields"].as_array().context("필드는 배열입니다")?;
    validate_view(
        layout,
        menu.get("layoutConfig").unwrap_or(&json!({})),
        fields,
    )?;
    if let Some(views) = menu.get("views") {
        for (key, config) in views.as_object().context("추가 보기는 객체입니다")? {
            ensure!(key != layout, "기본 보기가 중복됩니다");
            validate_view(key, config, fields)?;
        }
    }
    let mut names = std::collections::HashSet::new();
    let mut labels = std::collections::HashSet::new();
    for field in menu["fields"].as_array().context("필드는 배열입니다")? {
        let name = field["name"].as_str().unwrap_or_default().trim();
        ensure!(
            !name.is_empty() && !name.contains([':', '\r', '\n']) && names.insert(name),
            "필드 이름은 비워 두거나 중복할 수 없으며 콜론을 쓸 수 없습니다"
        );
        let label = field
            .get("label")
            .unwrap_or(&field["name"])
            .as_str()
            .unwrap_or_default()
            .trim();
        ensure!(
            !label.is_empty() && !label.contains([':', '\r', '\n']) && labels.insert(label),
            "필드 표시 이름은 비워 두거나 중복할 수 없으며 콜론을 쓸 수 없습니다"
        );
        match field["type"].as_str() {
            Some("text" | "number" | "date" | "checkbox" | "barcode") => {}
            Some("select") => ensure!(
                field["options"]
                    .as_array()
                    .is_some_and(|o| !o.is_empty() && o.iter().all(Value::is_string)),
                "선택 필드에는 선택지가 필요합니다"
            ),
            _ => bail!("필드 type은 text, number, date, select, checkbox, barcode 중 하나입니다"),
        }
    }
    if layout == "progress" || menu["views"].get("progress").is_some() {
        let stages = menu["fields"]
            .as_array()
            .and_then(|fields| fields.iter().find(|field| field["type"] == "select"))
            .and_then(|field| field["options"].as_array())
            .context("단계형 화면에는 선택 필드가 필요합니다")?;
        let mut seen = std::collections::HashSet::new();
        for stage in stages {
            let name = stage.as_str().unwrap_or_default().trim();
            ensure!(
                !name.is_empty() && !name.contains([',', '\n', '\r']) && seen.insert(name),
                "단계 이름은 비어 있거나 중복될 수 없으며 쉼표와 줄바꿈을 쓸 수 없습니다"
            );
        }
    }
    Ok(())
}

impl Host {
    pub(super) async fn menus(&self) -> Result<Vec<Value>> {
        let settings = self.0.store.call("get_settings", json!({})).await?;
        Ok(settings["custom_menus"]
            .as_array()
            .cloned()
            .unwrap_or_default())
    }

    /// id가 없으면 추가하고, 있으면 전달한 속성만 바꾼다.
    pub(super) async fn save_menu(&self, args: Value) -> Result<Value> {
        let _guard = self.0.settings.lock().await;
        let mut menus = self.menus().await?;
        let index = match args["id"].as_str() {
            Some(id) => menus.iter().position(|menu| menu["id"] == id),
            None => None,
        };
        let mut menu = match index {
            Some(index) => menus[index].clone(),
            None => {
                let id = args["id"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string()[..8].to_string());
                json!({"id":id,"icon":"folder","fields":[],"template":""})
            }
        };
        // Keep the previous default as a tab when an agent switches layouts.
        if let Some(next) = args["layout"].as_str() {
            let old = menu["layout"].as_str().unwrap_or("list").to_owned();
            if next != old {
                let previous = menu.get("layoutConfig").cloned().unwrap_or(json!({}));
                let selected = menu
                    .get_mut("views")
                    .and_then(Value::as_object_mut)
                    .and_then(|v| v.remove(next));
                menu["layoutConfig"] = selected.unwrap_or(json!({}));
                if index.is_some() && args.get("views").is_none() {
                    menu["views"][old] = previous;
                }
            }
        }
        for key in [
            "name",
            "icon",
            "fields",
            "template",
            "layout",
            "layoutConfig",
            "views",
            "html",
        ] {
            if !args[key].is_null() {
                menu[key] = args[key].clone();
            }
        }
        if let Some(tool) = args.get("tool") {
            if tool.is_null() || tool == &json!({}) {
                menu.as_object_mut().unwrap().remove("tool");
            } else {
                menu["tool"] = tool.clone();
            }
        }
        validate(&menu)?;
        ensure!(
            !menus
                .iter()
                .any(|other| other["id"] != menu["id"] && other["name"] == menu["name"]),
            "같은 이름의 메뉴가 있습니다"
        );
        match index {
            Some(index) => menus[index] = menu.clone(),
            None => menus.push(menu.clone()),
        }
        self.0
            .store
            .call("save_settings", json!({"custom_menus":menus}))
            .await?;
        Ok(menu)
    }

    pub(super) async fn delete_menu(&self, args: Value) -> Result<Value> {
        let _guard = self.0.settings.lock().await;
        let mut menus = self.menus().await?;
        let count = menus.len();
        menus.retain(|menu| menu["id"] != args["id"]);
        ensure!(menus.len() < count, "메뉴를 찾을 수 없습니다");
        self.0
            .store
            .call("save_settings", json!({"custom_menus":menus}))
            .await?;
        Ok(json!({"deleted":true}))
    }
}
