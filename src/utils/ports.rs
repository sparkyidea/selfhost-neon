/// Reserving costs one file descriptor per port, so a wider range is left alone. A clash is unlikely there anyway.
const MAX_RESERVED_PORTS: usize = 256;

pub fn allocate_random_port() -> std::io::Result<u16> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    Ok(port)
}

/// Keeps the kernel from using the compute ports as source ports of outgoing connections, for as long as the
/// returned sockets are held.
///
/// `PORT_RANGE` usually lies within the ephemeral range of Linux (32768-60999), so any outgoing connection of
/// neond or its child processes can take a compute port, and Postgres then fails to start with "Address
/// already in use". Linux does not pick a port that a socket is bound to. As the sockets set `SO_REUSEADDR` and
/// do not listen, Postgres and PgBouncer, which set it too, can still bind and listen on the port.
///
/// Other systems do not allow the second bind, so nothing is reserved there.
pub fn reserve_ports(range: std::ops::RangeInclusive<u16>) -> Vec<tokio::net::TcpSocket> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    if range.len() > MAX_RESERVED_PORTS {
        tracing::info!(
            "Compute port range {}-{} is too wide to reserve",
            range.start(),
            range.end()
        );
        return Vec::new();
    }
    range
        .filter_map(|port| {
            reserve_port(port)
                .inspect_err(|error| tracing::warn!("Failed to reserve compute port {}: {}", port, error))
                .ok()
        })
        .collect()
}

fn reserve_port(port: u16) -> std::io::Result<tokio::net::TcpSocket> {
    let socket = tokio::net::TcpSocket::new_v4()?;
    socket.set_reuseaddr(true)?;
    socket.bind((std::net::Ipv4Addr::UNSPECIFIED, port).into())?;
    Ok(socket)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn reserved_port_still_accepts_one_listener() {
        let port = allocate_random_port().unwrap();
        let reserved = reserve_ports(port..=port);
        assert_eq!(reserved.len(), 1);

        // The probe of ComputeEndpoint, then Postgres.
        drop(TcpListener::bind(("127.0.0.1", port)).expect("the probe must see a reserved port as free"));
        let _postgres = TcpListener::bind(("0.0.0.0", port)).expect("Postgres must be able to listen");
        assert!(TcpListener::bind(("127.0.0.1", port)).is_err(), "a port in use must not look free");
    }

    #[tokio::test]
    async fn wide_range_is_not_reserved() {
        assert!(reserve_ports(49152..=65535).is_empty());
    }
}
