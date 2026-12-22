// Keep the original diagnostic available on demand, but lead with the next useful step.
export function connectionHelp(raw: string, device = "SSH", host = "", port?:number) {
  if (/凭据不可用|invalid credential entry|credential does not belong|cannot open OS credential store/i.test(raw)) {
    return "无法读取已保存的凭据。请解锁系统凭据库并允许 Conch 访问，再重试。编辑框留空不会清除密码。";
  }
  if (/SSH host key changed|host key not recognized for existing host|identification has changed/i.test(raw)) {
    return "SSH 主机密钥已变更，尚未验证密码。请在连接页重新连接，核对弹窗指纹后确认更新。";
  }
  if (/cannot read known_hosts|could not persist and verify SSH host key/i.test(raw)) {
    return "无法读取或保存 SSH 主机密钥。请检查本机 known_hosts 文件及其权限。";
  }
  if (/no password stored/i.test(raw))return "这条连接没有已保存的密码，请在编辑连接中填写并保存。";
  if (device==="iOS" && ["localhost","127.0.0.1","::1"].includes(host) &&
      /connection refused|os error (?:61|111|10061)\b/i.test(raw)) {
    return "USB 转发端口"+(port?" "+port:"")+" 未就绪，尚未验证密码。请检查数据线、设备信任状态和手机上的 SSH 服务，再点重试。";
  }
  if(device==="iOS"&&["localhost","127.0.0.1","::1"].includes(host)
    && /connection timed out|connection reset|connection closed|early eof|disconnect|failed to fill whole buffer|unexpected eof/i.test(raw)) {
    return "USB 连接未完成 SSH 握手。请确认手机已解锁、已信任这台电脑，且手机端 SSH 服务正在运行。";
  }
  if (/ssh key file not found|failed to read ssh key file/i.test(raw)) {
    return "无法读取私钥文件。请在编辑连接中检查本机私钥路径和读取权限。";
  }
  if (/ssh agent unavailable/i.test(raw)) return "SSH Agent 不可用，请启动代理或改用私钥登录。";
  // The transport wraps DNS, timeout and refused connections in one generic context.
  // Inspect the cause before describing a host-key mismatch.
  raw = raw.replace(/^SSH connection or host key verification failed:\s*/i, "");
  if (/remote command timed out/i.test(raw)) {
    return "命令等待超时，远端可能已执行。请先核对结果，不要重复提交。";
  }
  if (/authentication timed out/i.test(raw)) {
    return "已联系到设备，但登录验证超时。请检查 SSH 登录方式。";
  }
  if (
    /authentication failed|invalid credentials|no password|private key|public key authentication/i.test(
      raw,
    )
  ) {
    return "登录验证失败。请核对用户名、密码或私钥。";
  }
  if (/host key|key changed|unknownkey/i.test(raw)) {
    return "设备身份校验失败。请先核对服务器的主机密钥是否变更。";
  }
  if (
    /connection timed out|operation timed out|connect timed out|network is unreachable|host is down|no route to host/i
      .test(raw)
  ) {
    const seconds = raw.match(/after (\d+) seconds/i)?.[1];
    const reason = /unreachable|host is down|no route/i.test(raw)
      ? "网络不可达"
      : "连接超时" + (seconds ? "（" + seconds + " 秒）" : "");
    const advice = device === "iOS"
      ? "唤醒手机，确认同一局域网或 USB 转发正常，并检查 SSH 端口。"
      : device === "ADB"
      ? "确认设备在线、已授权，并检查无线调试端口。"
      : "请检查设备是否在线、地址和端口是否正确，再重试。";
    return reason + "。" + advice;
  }
  if (/connection refused/i.test(raw)) {
    return "设备拒绝连接。请检查 SSH 服务是否开启，以及端口是否正确。";
  }
  if (
    /channel send error|connection reset|not connected|connection closed|broken pipe|early eof/i.test(
      raw,
    )
  ) {
    return "连接已中断，请重新连接。运行中的命令不会自动重发。";
  }
  if (/failed to lookup|nodename nor servname|name or service not known/i.test(raw)) {
    return "无法解析主机名，请检查地址拼写和 DNS。";
  }
  return raw;
}
