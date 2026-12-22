//! Two-device smoke test, over whichever network the devices can use. Run
//! with `invite` on one, then enter its one-time code on the other via stdin.
use std::{error::Error, time::Duration};
use tape_network::{Network, Protocol};
use tape_rendezvous::{Code, Operation, Rendezvous};
use tokio::time::timeout;

const ECHO: Protocol = Protocol("tape.echo/0");
const DEMO: Operation = Operation(false);

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let rendezvous = Rendezvous::new(None);
    if std::env::args().nth(1).as_deref() == Some("invite") {
        let invitation = rendezvous.invite(DEMO);
        println!("{}", invitation.code().display());
        let (session, mut requests) = invitation
            .accept_with(|notice| eprintln!("{notice:?}"), |net| net.listen(ECHO))
            .await?;
        let request = timeout(Duration::from_secs(10), requests.recv())
            .await?
            .ok_or("disconnected")?;
        assert_eq!(request.payload(), b"hello");
        request.respond(b"world".to_vec());
        // Keep the host alive until the guest has received the reply.
        timeout(Duration::from_secs(10), async {
            let mut peers = session.network.peers();
            peers.wait_for(|peers| peers.is_empty()).await.map(|_| ())
        })
        .await??;
    } else {
        let mut text = String::new();
        std::io::stdin().read_line(&mut text)?;
        let code = Code::parse(&text)?;
        if code.operation() != DEMO {
            return Err("not an echo invitation".into());
        }
        let session = rendezvous
            .connect(&code, |transport| eprintln!("Trying {transport:?}"))
            .await?;
        let reply = session
            .network
            .request(&session.peer, ECHO, b"hello".to_vec())
            .await?;
        assert_eq!(reply, b"world");
    }
    println!("Echo succeeded");
    Ok(())
}
