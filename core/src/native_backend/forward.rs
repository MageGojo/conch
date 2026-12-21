//! Local SSH forwarding: never open a public listener or replay an existing stream.
use super::{Backend, NativeConnectionManager};
use anyhow::{Result, bail, ensure};
use std::time::Duration;
use tokio::{
    net::TcpListener,
    task::{JoinHandle, JoinSet},
};
use tokio_util::sync::CancellationToken;

pub struct Forward {
    pub port: u16,
    stop: CancellationToken,
    worker: Option<JoinHandle<()>>,
}
impl Forward {
    pub fn running(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }
    pub async fn stop(mut self) {
        self.stop.cancel();
        if let Some(w) = self.worker.take() {
            let _ = w.await;
        }
    }
}
impl Drop for Forward {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl NativeConnectionManager {
    pub async fn forward(
        &self,
        id: &str,
        listen: u16,
        destination: &str,
        port: u16,
    ) -> Result<Forward> {
        ensure!(!destination.trim().is_empty() && port > 0, "invalid target");
        let client = self.client(id).await?;
        if !matches!(&*client.read().await, Backend::Ssh(_)) {
            bail!("forwarding requires SSH")
        }
        let listener = TcpListener::bind(("127.0.0.1", listen)).await?;
        let bound = listener.local_addr()?.port();
        let target = destination.to_owned();
        let stop = CancellationToken::new();
        let closing = stop.clone();
        let worker = tokio::spawn(async move {
            let mut streams = JoinSet::new();
            let mut health = tokio::time::interval(Duration::from_secs(2));
            loop {
                tokio::select! {
                    biased;
                    _=closing.cancelled()=>break,
                    _=health.tick()=>{
                        if let Ok(guard)=client.try_read() && !matches!(&*guard,Backend::Ssh(s) if s.is_connected()){break}
                    }
                    Some(_)=streams.join_next(),if !streams.is_empty()=>{},
                    event=listener.accept(),if streams.len()<64=>{
                        let Ok((mut socket,_))=event else{break};
                        let c=client.clone();
                        let dst=target.clone();
                        streams.spawn(async move{
                            let mut channel={
                                let lock=c.read().await;
                                let Backend::Ssh(s)=&*lock else{return};
                                let Ok(Ok(channel))=tokio::time::timeout(Duration::from_secs(15),s.direct(&dst,port)).await else{return};
                                channel
                            };
                            let _=tokio::io::copy_bidirectional(&mut socket,&mut channel).await;
                        });
                    }
                }
            }
            streams.shutdown().await;
        });
        Ok(Forward {
            port: bound,
            stop,
            worker: Some(worker),
        })
    }
}
