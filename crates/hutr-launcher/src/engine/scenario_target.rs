use super::*;
use hutr_core::model::role_selector;

struct References<'a> {
    cdp: &'a Cdp,
    session: &'a str,
    group: String,
}

impl Drop for References<'_> {
    fn drop(&mut self) {
        if let Ok((_, bytes)) = self.cdp.encode_command(
            Some(self.session),
            "Runtime.releaseObjectGroup",
            json!({"objectGroup": self.group}),
        ) {
            let _ = self.cdp.tx.try_send(bytes);
        }
    }
}

struct RestoreTab<'a> {
    cdp: &'a Cdp,
    target: Option<String>,
}

impl Drop for RestoreTab<'_> {
    fn drop(&mut self) {
        if let Some(target) = self.target.take() {
            if let Ok((_, bytes)) =
                self.cdp
                    .encode_command(None, "Target.activateTarget", json!({"targetId":target}))
            {
                let _ = self.cdp.tx.try_send(bytes);
            }
        }
    }
}

impl Browser {
    pub(super) async fn scenario_screenshot(&self, session: &str) -> Result<String> {
        if self.eval(session, "document.hidden", None).await? != true {
            return self.screenshot(session).await;
        }
        let previous = if self.driver_strategy().is_some() {
            self.default_tab()
                .filter(|(_, current)| current != session)
                .map(|(target, _)| target)
        } else {
            None
        };
        let mut restore = RestoreTab {
            cdp: &self.cdp,
            target: previous,
        };
        self.cdp
            .call(Some(session), "Page.bringToFront", json!({}))
            .await?;
        let image = self.screenshot(session).await;
        if let Some(target) = &restore.target {
            self.cdp
                .call(None, "Target.activateTarget", json!({"targetId":target}))
                .await
                .context("Не удалось вернуть выбранную вкладку Selenium")?;
            restore.target = None;
        }
        image
    }

    pub(super) async fn eval_target(
        &self,
        session: &str,
        selector: &str,
        context: Option<i64>,
        expression: impl FnOnce(&str) -> String,
    ) -> Result<Value> {
        let Some((role, name)) = role_selector(selector)? else {
            return self
                .eval(
                    session,
                    &expression(&element_expression(selector)?),
                    context,
                )
                .await;
        };
        let refs = References {
            cdp: &self.cdp,
            session,
            group: uuid::Uuid::new_v4().to_string(),
        };
        let mut document = json!({"expression":"document", "objectGroup":refs.group});
        if let Some(id) = context {
            document["contextId"] = json!(id);
        }
        let root = self
            .cdp
            .call(Some(session), "Runtime.evaluate", document)
            .await?;
        let root_id = root["result"]["objectId"]
            .as_str()
            .context("Нет документа для поиска по роли")?;
        let tree = if self.eval(session, "document.hidden", context).await? == true {
            self.cdp
                .call(Some(session), "Accessibility.getFullAXTree", json!({}))
                .await?
        } else {
            self.cdp
                .call(
                    Some(session),
                    "Accessibility.queryAXTree",
                    json!({
                        "objectId":root_id, "role":role, "accessibleName":name
                    }),
                )
                .await?
        };
        let mut nodes = tree["nodes"]
            .as_array()
            .context("Нет дерева доступности Chromium")?
            .iter()
            .filter(|node| {
                node["ignored"] == false
                    && node["role"]["value"] == role
                    && node["name"]["value"] == name
            });
        let argument = if let Some(node) = nodes.next() {
            ensure!(nodes.next().is_none(), "Найдено несколько элементов с этой ролью и именем. Уточните селектор через CSS или testid.");
            let id = node["backendDOMNodeId"]
                .as_u64()
                .context("У элемента нет узла DOM")?;
            let mut params = json!({"backendNodeId":id, "objectGroup":refs.group});
            if let Some(id) = context {
                params["executionContextId"] = json!(id);
            }
            let reply = self
                .cdp
                .call(Some(session), "DOM.resolveNode", params)
                .await?;
            let object = reply["object"]["objectId"]
                .as_str()
                .context("Элемент изменился во время поиска")?;
            json!({"objectId":object})
        } else {
            json!({"value":null})
        };
        let function = format!("function(target) {{ return ({}); }}", expression("target"));
        let output = self
            .cdp
            .call(
                Some(session),
                "Runtime.callFunctionOn",
                json!({
                    "objectId":root_id, "functionDeclaration":function, "arguments":[argument],
                    "returnByValue":true, "awaitPromise":true, "objectGroup":refs.group
                }),
            )
            .await?;
        ensure!(
            output.get("exceptionDetails").is_none(),
            "Проверьте наличие и доступность элемента с указанной ролью и именем"
        );
        Ok(output["result"]["value"].clone())
    }
}
