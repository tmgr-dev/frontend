use super::*;

const SHELL_LAYOUT_FILE: &str = "shell_layout.json";

impl Runner {
    pub(super) fn shell_layout_get(&self, conn: &Conn) -> Result<Value, ApiErr> {
        shell_layout_client(conn)?;
        let _g = lock(&self.layout_lock);
        let layout = read_layout(&self.cfg.dir.join(SHELL_LAYOUT_FILE))?;
        Ok(serde_json::json!({ "layout": layout }))
    }

    pub(super) fn shell_layout_set(&self, conn: &Conn, p: &Value) -> Result<Value, ApiErr> {
        shell_layout_client(conn)?;
        let layout = p
            .get("layout")
            .filter(|l| l.is_object())
            .ok_or_else(|| api(ErrorCode::InvalidParams, "layout must be a JSON object"))?;
        let bytes =
            serde_json::to_vec(layout).map_err(|e| api(ErrorCode::InvalidParams, e.to_string()))?;
        if bytes.len() > MAX_LAYOUT {
            return Err(api(ErrorCode::InvalidParams, "layout is too large"));
        }
        let _g = lock(&self.layout_lock);
        write_atomic(&self.cfg.dir.join(SHELL_LAYOUT_FILE), &bytes)
            .map_err(|e| api(ErrorCode::Internal, e.to_string()))?;
        Ok(Value::Null)
    }
}

fn read_layout(path: &Path) -> Result<Value, ApiErr> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let unreadable = || api(ErrorCode::Internal, "the saved shell layout is unreadable");
    let f = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Value::Null),
        Err(_) => return Err(unreadable()),
    };
    if !f.metadata().map_err(|_| unreadable())?.is_file() {
        return Err(unreadable());
    }
    let mut bytes = Vec::new();
    f.take(MAX_LAYOUT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| unreadable())?;
    if bytes.len() > MAX_LAYOUT {
        return Err(unreadable());
    }
    serde_json::from_slice::<Value>(&bytes)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(unreadable)
}

fn shell_layout_client(conn: &Conn) -> Result<(), ApiErr> {
    if conn.client == CLIENT_CLI || conn.client == CLIENT_DESKTOP {
        Ok(())
    } else {
        Err(api(
            ErrorCode::Forbidden,
            "the shell layout is available only to the tmgr CLI and the desktop app",
        ))
    }
}
