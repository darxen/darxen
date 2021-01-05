
use anyhow::Error;
use ftp::FtpStream;
use futures::{
    channel::{mpsc, oneshot},
    prelude::*,
};

#[derive(Debug)]
enum Request {
    FetchLatest,
}

#[derive(Debug, Clone)]
pub struct Client {
    send: mpsc::Sender<Request>,
}

impl Client {
    pub fn new() -> Result<(Self, impl Future<Output = ()>), Error> {
        let (send, recv) = mpsc::channel(0);

        Ok((Self { send }, start(recv)?))
    }
}

fn start(recv: mpsc::Receiver<Request>) -> Result<impl Future<Output = ()>, Error> {
    let stream = FtpStream::connect(("localhost", 23))?;

    let (done, wait_done) = oneshot::channel::<()>();

    let thread = std::thread::Builder::new()
        .name("ftp-client".into())
        .spawn(move || {
            run(recv, stream);
            drop(done);
        })?;

    Ok(async move {
        let _ = wait_done.await;
        let () = thread.join().unwrap();
    })
}

fn run(recv: mpsc::Receiver<Request>, mut stream: FtpStream) {

    /*
    enum State {
        Closed,
    }

    let mut state = State::Closed;

    for req in futures::executor::block_on_stream(recv) {

        match req {
            Request::FetchLatest => {
                stream.retr(filename, reader)
            }
        }

    }
    */
}
