use std::convert::Infallible;
use warp::Filter;

#[tokio::main]
async fn main() {
    env_logger::Builder::from_default_env()
        .target(env_logger::Target::Stdout)
        .format_timestamp(None)
        .init();

    let routes = warp::path!("test")
        .and_then(|| async move { Result::<String, Infallible>::Ok(format!("Hello World!")) });

    let routes = routes.or(warp::path!("param" / String).map(|param| format!("Hello {:?}", param)));
    let app = routes.with(warp::log("darxend"));

    warp::serve(app).run(([127, 0, 0, 1], 4848)).await;
}
