fn main() {
    // memory-serve 2.4.0 的动态加载在 Windows 下会生成非法路径（反斜杠被二次转义），
    // 因此 debug 构建也直接嵌入前端产物。
    memory_serve::load_directory_with_embed("./template/dist", true);
}
