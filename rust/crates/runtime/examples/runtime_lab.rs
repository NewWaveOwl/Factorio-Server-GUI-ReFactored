fn main() -> std::io::Result<()> {
    server_runtime::rehearsal::run(&std::env::args().skip(1).collect::<Vec<_>>())
}
