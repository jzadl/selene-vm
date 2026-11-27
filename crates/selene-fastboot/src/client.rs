//! Host-side fastboot TCP client.
//!
//! Public source, named at the point of use: **AOSP
//! `platform_system_core`** (GitHub mirror `aosp-mirror/platform_system_core`),
//! file `fastboot/README.md`, ref `main`, commit
//! `a3b721a32242006b59cb12bd62c9133632af3a2d`, sections "Transport and
//! Framing", "Command Reference", and "TCP Protocol v1". The client speaks the
//! `FB01` handshake and `OKAY`/`FAIL`/`INFO`/`TEXT`/`DATA` flow defined there.

use crate::protocol::{
    handshake_client, read_response, write_data, write_frame, Response,
};
use anyhow::{bail, Context, Result};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::time::Duration;

pub struct FastbootClient {
    stream: TcpStream,
}

impl FastbootClient {
    pub fn connect<A: ToSocketAddrs>(addr: A) -> Result<Self> {
        let stream = TcpStream::connect(addr).context("connecting to virtual fastboot TCP server")?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(Duration::from_secs(30)))?;
        stream.set_write_timeout(Some(Duration::from_secs(30)))?;
        let mut client = FastbootClient { stream };
        handshake_client(&mut client.stream)?;
        Ok(client)
    }

    pub fn shutdown(&self) -> Result<()> {
        self.stream.shutdown(Shutdown::Both)?;
        Ok(())
    }

    fn read_responses(&mut self) -> Result<(Vec<String>, Response)> {
        let mut messages = Vec::new();
        loop {
            let response = read_response(&mut self.stream)?;
            match response {
                Response::Info(s) | Response::Text(s) => messages.push(s),
                Response::Okay(_) | Response::Fail(_) | Response::Data(_) => {
                    return Ok((messages, response))
                }
            }
        }
    }

    fn finish(terminal: Response, messages: Vec<String>, context: &str) -> Result<Vec<String>> {
        match terminal {
            Response::Okay(_) => Ok(messages),
            Response::Fail(reason) => bail!("{} failed: {}", context, reason),
            Response::Data(_) => bail!("{} unexpectedly entered a data phase", context),
            Response::Info(_) | Response::Text(_) => unreachable!(),
        }
    }

    fn simple_command(&mut self, command: &str) -> Result<Vec<String>> {
        write_frame(&mut self.stream, command.as_bytes())?;
        let (messages, terminal) = self.read_responses()?;
        Self::finish(terminal, messages, command)
    }

    pub fn getvar(&mut self, key: &str) -> Result<String> {
        write_frame(&mut self.stream, format!("getvar:{}", key).as_bytes())?;
        let (_messages, terminal) = self.read_responses()?;
        match terminal {
            Response::Okay(value) => Ok(value),
            Response::Fail(reason) => bail!("getvar:{} failed: {}", key, reason),
            Response::Data(_) => bail!("getvar:{} unexpectedly entered a data phase", key),
            Response::Info(_) | Response::Text(_) => unreachable!(),
        }
    }

    pub fn getvar_all(&mut self) -> Result<Vec<(String, String)>> {
        write_frame(&mut self.stream, b"getvar:all")?;
        let (messages, terminal) = self.read_responses()?;
        Self::finish(terminal, messages.clone(), "getvar:all")?;
        let mut out = Vec::with_capacity(messages.len());
        for line in messages {
            let (key, value) = line
                .rsplit_once(": ")
                .with_context(|| format!("malformed getvar INFO line {:?}", line))?;
            out.push((key.to_string(), value.to_string()));
        }
        Ok(out)
    }

    pub fn download(&mut self, data: &[u8]) -> Result<Vec<String>> {
        let command = format!("download:{:08x}", data.len());
        write_frame(&mut self.stream, command.as_bytes())?;
        let (mut messages, terminal) = self.read_responses()?;
        match terminal {
            Response::Data(n) if n as usize == data.len() => {}
            Response::Data(n) => bail!(
                "server announced DATA 0x{:x} bytes but the payload is 0x{:x}",
                n,
                data.len()
            ),
            Response::Okay(_) => bail!("download did not enter a data phase"),
            Response::Fail(reason) => bail!("download failed: {}", reason),
            Response::Info(_) | Response::Text(_) => unreachable!(),
        }
        write_data(&mut self.stream, data)?;
        let (post, terminal) = self.read_responses()?;
        messages.extend(post);
        Self::finish(terminal, messages, "download")
    }

    pub fn flash(&mut self, partition: &str) -> Result<Vec<String>> {
        self.simple_command(&format!("flash:{}", partition))
    }

    pub fn erase(&mut self, partition: &str) -> Result<Vec<String>> {
        self.simple_command(&format!("erase:{}", partition))
    }

    pub fn set_active(&mut self, slot: &str) -> Result<Vec<String>> {
        self.simple_command(&format!("set_active:{}", slot))
    }

    pub fn continue_boot(&mut self) -> Result<Vec<String>> {
        self.simple_command("continue")
    }

    pub fn reboot(&mut self, target: &str) -> Result<Vec<String>> {
        let command = if target.is_empty() {
            "reboot".to_string()
        } else {
            format!("reboot-{}", target)
        };
        self.simple_command(&command)
    }

    pub fn snapshot(&mut self) -> Result<Vec<(String, String)>> {
        self.getvar_all()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn getvar_info_lines_parse_keys_with_colons() {
        let lines = vec![
            "partition-size:boot_a: 4000000".to_string(),
            "variant: ".to_string(),
            "version-bootloader: selene-f7e84c13d".to_string(),
        ];
        let parsed: Vec<(String, String)> = lines
            .into_iter()
            .map(|line| {
                let (k, v) = line.rsplit_once(": ").unwrap();
                (k.to_string(), v.to_string())
            })
            .collect();
        assert_eq!(parsed[0], ("partition-size:boot_a".into(), "4000000".into()));
        assert_eq!(parsed[1], ("variant".into(), "".into()));
        assert_eq!(parsed[2].1, "selene-f7e84c13d");
    }

    #[test]
    fn finish_rejects_unexpected_data_phase() {
        assert!(FastbootClient::finish(Response::Data(1), Vec::new(), "flash:boot").is_err());
    }
}
