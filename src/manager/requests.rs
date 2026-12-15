use super::*;

impl Manager {
    pub fn request_gateway(&self, id: Option<Uuid>) -> Result<Option<std::net::SocketAddr>> {
        let Some(id) = id else { return Ok(None) };
        let session = self.session(id)?;
        ensure!(session.settings.runtime != ProfileRuntime::Isolated, "Изолированный профиль работает без сетевого маршрута");
        if let Some(gateway) = &session.gateway {
            ensure!(gateway.active().is_some(), "Профиль ожидает рабочий прокси");
            return Ok(Some(gateway.address()));
        }
        Ok(None)
    }

    pub async fn web_request(&self, request: Option<EditorRequest>, collection_id: Option<Uuid>,
        saved_id: Option<Uuid>, secrets: Variables) -> Result<EditorResponse> {
        let config = self.store.snapshot()?;
        let saved = saved_id.map(|id| config.saved_requests.get(&id).context("Запрос не найден")).transpose()?;
        let collection_id = match saved {
            Some(saved) => {
                ensure!(collection_id.is_none_or(|id| id == saved.collection_id), "Запрос находится в другой коллекции");
                Some(saved.collection_id)
            }
            None => collection_id,
        };
        let mut request = request.or_else(|| saved.map(|saved| saved.request.clone())).context("Укажите запрос")?;
        if let Some(id) = collection_id {
            let collection = config.request_collections.get(&id).context("Коллекция не найдена")?;
            request = request.expand(collection, &secrets)?;
        } else {
            ensure!(secrets.is_empty(), "Для передачи секретов выберите коллекцию");
        }
        let method = request.validate_shape()?.to_string();
        let profile_id = request.profile_id;
        let start = Instant::now();
        let result = match self.request_gateway(profile_id) {
            Ok(gateway) => request_editor::send(request, gateway).await,
            Err(error) => Err(error),
        };
        let response = result.as_ref().ok();
        self.record_activity("requests", &json!({
            "time":now(), "requestId":saved_id, "requestName":saved.map(|saved| &saved.name),
            "profileId":profile_id, "method":method, "status":response.map(|response| response.status),
            "durationMs":response.map_or_else(|| start.elapsed().as_millis(), |response| response.duration_ms),
        }));
        result
    }
}
