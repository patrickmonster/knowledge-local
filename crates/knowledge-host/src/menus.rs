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
    let mut names = std::collections::HashSet::new();
    for field in menu["fields"].as_array().context("필드는 배열입니다")? {
        let name = field["name"].as_str().unwrap_or_default().trim();
        ensure!(
            !name.is_empty() && !name.contains([':', '\r', '\n']) && names.insert(name),
            "필드 이름은 비워 두거나 중복할 수 없으며 콜론을 쓸 수 없습니다"
        );
        match field["type"].as_str() {
            Some("text" | "number" | "date" | "checkbox") => {}
            Some("select") => ensure!(
                field["options"]
                    .as_array()
                    .is_some_and(|o| !o.is_empty() && o.iter().all(Value::is_string)),
                "선택 필드에는 선택지가 필요합니다"
            ),
            _ => bail!("필드 type은 text, number, date, select, checkbox 중 하나입니다"),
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
        for key in ["name", "icon", "fields", "template"] {
            if !args[key].is_null() {
                menu[key] = args[key].clone();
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
