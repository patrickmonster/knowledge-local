use anyhow::{Context, Result};
use serde_json::Value;
use std::thread;
use tokio::sync::{mpsc, oneshot};

struct Request {
    op: String,
    args: Value,
    reply: oneshot::Sender<Result<Value>>,
}
#[derive(Clone)]
pub(super) struct Worker(mpsc::Sender<Request>);

impl Worker {
    pub fn spawn(
        name: &str,
        mut work: impl FnMut(&str, Value) -> Result<Value> + Send + 'static,
    ) -> Result<Self> {
        let (tx, mut rx) = mpsc::channel::<Request>(32);
        thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                while let Some(request) = rx.blocking_recv() {
                    let result = work(&request.op, request.args);
                    let _ = request.reply.send(result);
                }
            })?;
        Ok(Self(tx))
    }
    pub async fn call(&self, op: &str, args: Value) -> Result<Value> {
        let (reply, recv) = oneshot::channel();
        self.0
            .send(Request {
                op: op.to_owned(),
                args,
                reply,
            })
            .await
            .context("작업 스레드가 종료됐습니다")?;
        recv.await.context("작업 응답이 중단됐습니다")?
    }
}
