async fn dispatch(s: &Local, m: &str, tail: &[&str], v: Value) -> Result<Response> {
    let p = &s.engine;
    match (m,tail){
        ("GET",["preferences"|"resume"])|("POST",["storage",_])=>fields(&v,&[])?,
        ("GET",["overview"])=>ensure!(v==json!({})||v==json!({"view":"counts"}),"invalid_input"),
        _=>{}
    }
    let out = match (m, tail) {
        ("GET", ["preferences"]) => preferences::read(),
        ("POST", ["preferences"]) => return preferences::save(v),
        ("GET", ["resume"]) => json!(p.resume().await?),
        ("GET", ["overview"]) if v["view"] == "counts" => counts(p).await?,
        ("GET", ["overview"]) => summary(p).await?,
        ("GET", ["activity"]) => activity(p, &v).await?,
        ("POST", ["storage", op]) => s.storage(op).await?,
        _ => return web_api::route(s, m, tail, v).await,
    };
    Ok(Json(out).into_response())
}

impl web_api::Host for Local {
    fn engine(&self) -> Engine {
        self.engine.clone()
    }
    async fn cards(&self, items: Vec<work::Request>) -> Result<Vec<Value>> {
        Ok(self.engine.local_tasks(items).await?.into_iter().map(|row|json!(row)).collect())
    }
    async fn graph(&self, key: &str) -> Result<Value> {
        neighborhood(&self.engine, key).await
    }
    async fn commit(&self, id: &str, cmd: Command) -> Result<Value> {
        self.engine
            .mutate(id, cmd)
            .await
            .map(|r| serde_json::json!(r))
    }
}
