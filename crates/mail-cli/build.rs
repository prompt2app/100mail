// Windows：静态链接 VC 运行库，100mail.exe 在没装「VC++ 运行库」的电脑上也能直接运行
// （不这样做会报 0xC0000135 找不到 DLL；桌面应用由 tauri-build 用同样的方式处理）。其它平台不做任何事。
fn main() {
    static_vcruntime::metabuild();
}
