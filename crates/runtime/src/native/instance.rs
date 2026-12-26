// The single instance lock of Windows and Linux. The first instance locks `SingletonLock` in the userData folder and
// listens on a loopback port. A second instance reads the port and a token from `SingletonPort`, which only the
// user can read, and sends its arguments there.
use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

type Owner = (std::fs::File, std::net::SocketAddr, Arc<AtomicBool>);
static OWNER: Mutex<Option<Owner>> = Mutex::new(None);
static EVENTS: Mutex<Vec<Value>> = Mutex::new(Vec::new());

pub(crate) fn request(arguments: &Value) -> Result<bool> {
  if OWNER
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
    .is_some()
  {
    return Ok(true);
  }
  let folder = std::path::Path::new(
    arguments["dir"]
      .as_str()
      .context("Expected the userData folder")?,
  );
  std::fs::create_dir_all(folder)?;
  let lock = std::fs::OpenOptions::new()
    .create(true)
    .truncate(false)
    .write(true)
    .open(folder.join("SingletonLock"))?;
  let info = folder.join("SingletonPort");
  match lock.try_lock() {
    Ok(()) => {}
    Err(std::fs::TryLockError::WouldBlock) => {
      // The owner writes the port file just after it takes the lock.
      for _ in 0..50 {
        if let Ok(text) = std::fs::read_to_string(&info)
          && let Some((port, token)) = text.trim().split_once(' ')
          && let Ok(mut stream) = TcpStream::connect((Ipv4Addr::LOCALHOST, port.parse()?))
        {
          let message =
            json!({"argv":arguments["argv"],"cwd":arguments["cwd"],"data":arguments["data"]});
          stream.write_all(format!("{token}\n{message}").as_bytes())?;
          return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(20));
      }
      bail!("Cannot reach the first application instance");
    }
    Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
  }
  // The file of an owner that crashed names a port that another program can have now.
  let _ = std::fs::remove_file(&info);
  let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
  let address = listener.local_addr()?;
  let token = {
    use std::hash::{BuildHasher, RandomState};
    format!(
      "{:016x}{:016x}",
      RandomState::new().hash_one(0),
      RandomState::new().hash_one(1)
    )
  };
  let mut file = std::fs::OpenOptions::new();
  file.write(true).create(true).truncate(true);
  #[cfg(unix)]
  std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o600);
  file
    .open(&info)?
    .write_all(format!("{} {token}", address.port()).as_bytes())?;
  let released = Arc::new(AtomicBool::new(false));
  *OWNER.lock().unwrap_or_else(PoisonError::into_inner) = Some((lock, address, released.clone()));
  let waker = crate::engine::Waker::current();
  std::thread::Builder::new()
    .name("omapp-instance".into())
    .stack_size(128 << 10)
    .spawn(move || {
      for stream in listener.incoming() {
        if released.load(Ordering::Acquire) {
          break;
        }
        let Ok(stream) = stream else { continue };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut reader = BufReader::new(stream.take(1 << 20));
        let mut line = String::new();
        let mut message = String::new();
        if reader.read_line(&mut line).is_err()
          || line.trim_end() != token
          || reader.read_to_string(&mut message).is_err()
        {
          continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(&message) else {
          continue;
        };
        EVENTS.lock().unwrap_or_else(PoisonError::into_inner).push(json!({
          "type":"app","event":"second-instance","args":message["argv"],"cwd":message["cwd"],"data":message["data"]
        }));
        waker.wake();
      }
    })?;
  Ok(true)
}

pub(crate) fn release() {
  if let Some((lock, address, released)) =
    OWNER.lock().unwrap_or_else(PoisonError::into_inner).take()
  {
    let _ = lock.unlock();
    released.store(true, Ordering::Release);
    // Wakes the listener, which then ends.
    let _ = TcpStream::connect(address);
  }
}

pub(crate) fn take() -> Vec<Value> {
  std::mem::take(&mut *EVENTS.lock().unwrap_or_else(PoisonError::into_inner))
}

#[cfg(test)]
mod tests {
  #[test]
  fn a_second_instance_sends_its_arguments_to_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let request = |data: serde_json::Value| {
      super::request(
        &serde_json::json!({"dir":dir.path(),"argv":["app","--open"],"cwd":"/work","data":data}),
      )
      .unwrap()
    };
    assert!(request(1.into()));
    assert!(request(2.into()));
    // A second process holds its own file handle, so the lock of this one blocks it.
    let owner = super::OWNER.lock().unwrap().take().unwrap();
    assert!(!request(3.into()));
    *super::OWNER.lock().unwrap() = Some(owner);
    let mut events = Vec::new();
    for _ in 0..100 {
      events.extend(super::take());
      if !events.is_empty() {
        break;
      }
      std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
      events,
      [
        serde_json::json!({"type":"app","event":"second-instance","args":["app","--open"],"cwd":"/work","data":3})
      ]
    );
    super::release();
    assert!(request(4.into()));
    super::release();
  }
}
