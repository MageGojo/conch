//! Original short explanations for the desktop, not command strings to auto-run.
// command, explanation, normal platform, example (empty means no safe default)
pub const GUIDE: &[(&str, &str, &str, &str)] = &[
    ("ls", "列出当前文件夹里的文件和子文件夹", "all", "ls"),
    ("pwd", "显示当前所在文件夹的完整路径", "all", "pwd"),
    ("ll", "查看详细列表，包括隐藏文件", "all", "ll"),
    ("cd", "切换到指定文件夹", "all", "cd .."),
    ("ls -la", "详细列出所有文件，包括隐藏文件", "unix", "ls -la"),
    (
        "ls -lh",
        "查看文件详情，大小用 KB、MB 等显示",
        "unix",
        "ls -lh",
    ),
    ("cd ..", "返回上一级文件夹", "all", "cd .."),
    ("cd ~", "返回当前用户的主目录", "all", "cd ~"),
    ("whoami", "查看当前登录的用户名", "all", "whoami"),
    ("date", "查看设备的日期和时间", "all", "date"),
    ("uname", "查看系统信息", "unix", "uname -a"),
    ("uname -a", "查看系统、内核和处理器信息", "unix", "uname -a"),
    ("df", "查看各分区的磁盘空间", "unix", "df -h"),
    ("df -h", "查看磁盘总容量、已用和可用空间", "unix", "df -h"),
    ("du", "统计文件或文件夹占用的空间", "unix", "du -sh ."),
    (
        "du -sh .",
        "统计当前文件夹总大小，文件多时会较慢",
        "unix",
        "du -sh .",
    ),
    ("uptime", "查看开机时长和系统负载", "unix", "uptime"),
    ("id", "查看用户和所属用户组", "unix", "id"),
    ("ps", "列出正在运行的进程", "all", "ps"),
    ("cat", "显示文本文件的内容", "all", "cat "),
    ("head", "查看文本文件开头几行", "unix", "head -n 10 "),
    (
        "tail",
        "查看文本末尾几行，适合看日志",
        "unix",
        "tail -n 20 ",
    ),
    ("wc", "统计行数、单词数或字节数", "unix", "wc -l "),
    ("grep", "在文本中搜索关键词", "unix", "grep -n "),
    ("find", "按文件名等条件查找文件", "unix", "find . -name "),
    ("which", "查找程序所在的路径", "unix", "which "),
    ("stat", "查看文件大小、权限和时间等信息", "unix", "stat "),
    ("mkdir", "创建文件夹", "all", "mkdir "),
    ("touch", "创建空文件或更新文件时间", "unix", "touch "),
    ("cp", "复制文件，可能覆盖目标", "all", "cp "),
    ("mv", "移动文件或改名，可能覆盖目标", "all", "mv "),
    ("rm", "删除文件，通常不能从回收站恢复", "all", ""),
    ("rmdir", "删除空文件夹", "all", ""),
    ("unlink", "删除指定文件或链接", "unix", ""),
    ("chmod", "修改文件权限", "unix", ""),
    ("git", "管理代码版本", "all", "git status"),
    (
        "git status",
        "查看当前分支和未提交的改动",
        "all",
        "git status",
    ),
    ("docker ps", "列出运行中的容器", "all", "docker ps"),
    ("free", "查看内存使用情况", "linux", "free -h"),
    ("lsblk", "列出磁盘和分区", "linux", "lsblk"),
    (
        "apt",
        "管理 Debian 或 Ubuntu 的软件包",
        "linux",
        "apt list --installed",
    ),
    (
        "systemctl",
        "查看或管理系统服务",
        "linux",
        "systemctl --failed --no-pager",
    ),
    ("ip", "查看或配置网络接口", "linux", "ip addr"),
    ("sw_vers", "查看 macOS 系统版本", "macos", "sw_vers"),
    (
        "brew",
        "管理 Homebrew 软件包",
        "desktop-unix",
        "brew --version",
    ),
    ("open", "在 Mac 上打开文件或文件夹", "macos", "open ."),
    ("ifconfig", "查看网络接口与地址", "unix", "ifconfig"),
    (
        "getprop",
        "读取 Android 系统属性",
        "android",
        "getprop ro.build.version.release",
    ),
    ("pm", "查看 Android 应用包", "android", "pm list packages"),
    ("dir", "查看 Windows 目录列表", "windows", "dir"),
    (
        "Get-ChildItem",
        "列出当前目录的文件和文件夹",
        "windows",
        "Get-ChildItem",
    ),
    (
        "Get-Location",
        "显示当前所在的完整路径",
        "windows",
        "Get-Location",
    ),
    (
        "Get-PSDrive",
        "列出驱动器和可用空间",
        "windows",
        "Get-PSDrive",
    ),
    ("Get-Process", "查看运行中的进程", "windows", "Get-Process"),
    ("Get-Content", "读取文本文件", "windows", "Get-Content "),
    ("ipconfig", "查看 Windows 网络配置", "windows", "ipconfig"),
    ("tasklist", "列出 Windows 进程", "windows", "tasklist"),
    (
        "systeminfo",
        "查看 Windows 系统信息",
        "windows",
        "systeminfo",
    ),
    ("Remove-Item", "删除指定的文件或文件夹", "windows", ""),
    ("del", "删除指定的文件", "windows", ""),
    ("rd", "删除文件夹", "windows", ""),
    ("cls", "清空 Windows 终端屏幕", "windows", "cls"),
    ("clear", "清空当前标签的输出，不删除文件", "all", "clear"),
];

pub fn correction(command: &str) -> Option<&'static str> {
    let words = shlex::split(command)?;
    let first = words.first()?;
    if first.len() < 2
        || first.len() > 24
        || !first.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
    {
        return None;
    }
    let word = first.to_ascii_lowercase();
    if GUIDE
        .iter()
        .any(|(k, _, _, _)| k.eq_ignore_ascii_case(&word))
    {
        return None;
    }
    GUIDE
        .iter()
        .filter(|(cmd, _, _, example)| !cmd.contains(' ') && !example.is_empty())
        .filter(|(cmd, _, _, _)| cmd.len().abs_diff(word.len()) <= 1)
        .find(|(cmd, _, _, _)| strsim::osa_distance(&word, &cmd.to_ascii_lowercase()) == 1)
        .map(|entry| entry.0)
}

#[test]
fn suggests_only_a_name_never_a_destructive_correction() {
    assert_eq!(correction("sl"), Some("ls"));
    assert_eq!(correction("pwwd"), Some("pwd"));
    assert_ne!(correction("mr"), Some("rm"));
    assert_eq!(correction("ls -l"), None);
}
