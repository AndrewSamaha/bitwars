fn main() -> anyhow::Result<()> {
    std::env::set_current_dir(env!("CARGO_MANIFEST_DIR"))?;
    rts_engine::io::env::load_env();
    serve()
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn serve() -> anyhow::Result<()> {
    rts_engine::battle::run().await
}

