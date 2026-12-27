use anyhow::{bail, Result};
use quinn::{RecvStream, SendStream};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

const MAX_CTRL_FRAME: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum P2pRequest {
    GetManifest { token: String },
    GetChunk { token: String, index: u32 },
}

pub async fn write_json_frame<T: Serialize>(send: &mut SendStream, msg: &T) -> Result<()> {
    let payload = serde_json::to_vec(msg)?;
    let len = payload.len() as u32;
    send.write_all(&len.to_be_bytes()).await?;
    send.write_all(&payload).await?;
    Ok(())
}

pub async fn read_json_frame<T: DeserializeOwned>(recv: &mut RecvStream) -> Result<T> {
    let mut len_buf = [0u8; 4];
    recv.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_CTRL_FRAME {
        bail!("control frame ({len} bytes) exceeds maximum limit");
    }
    let mut buf = vec![0u8; len];
    recv.read_exact(&mut buf).await?;
    Ok(serde_json::from_slice(&buf)?)
}

pub async fn write_chunk_frame(send: &mut SendStream, result: Result<&[u8], &str>) -> Result<()> {
    match result {
        Ok(bytes) => {
            send.write_all(&[0u8]).await?;
            send.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
            send.write_all(bytes).await?;
        }
        Err(err_msg) => {
            let b = err_msg.as_bytes();
            send.write_all(&[1u8]).await?;
            send.write_all(&(b.len() as u32).to_be_bytes()).await?;
            send.write_all(b).await?;
        }
    }
    Ok(())
}

pub async fn read_chunk_frame(recv: &mut RecvStream, max_chunk: usize) -> Result<Vec<u8>> {
    let mut status = [0u8; 1];
    recv.read_exact(&mut status).await?;
    let mut len_buf = [0u8; 4];
    recv.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > max_chunk + 4096 {
        bail!("chunk payload ({len} bytes) exceeds expected chunk limit");
    }
    let mut buf = vec![0u8; len];
    recv.read_exact(&mut buf).await?;
    if status[0] != 0 {
        let msg = String::from_utf8_lossy(&buf);
        bail!("remote peer error: {msg}");
    }
    Ok(buf)
}
