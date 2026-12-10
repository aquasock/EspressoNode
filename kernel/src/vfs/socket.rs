use super::inode::{DirEntry, Inode, InodeKind};
use crate::arch::xtensa::sync::Mutex as KMutex;
use crate::prelude::*;
use smoltcp::iface::SocketHandle;

pub const SO_RCVTIMEO: u32 = 0x1006;
pub const FIONBIO: u32 = 0x5421;

pub struct SocketInode {
    pub handle: KMutex<SocketHandle>,
    pub is_udp: bool,
    pub is_icmp: bool,
    pub remote_endpoint: KMutex<Option<smoltcp::wire::IpEndpoint>>,
    pub local_port: KMutex<Option<u16>>,
    pub recv_timeout_ms: core::sync::atomic::AtomicU32,
    /// Wall-clock deadline for the current receive wait, or 0 when no wait is
    /// in progress. Set on the first attempt that finds no data and cleared
    /// when data arrives or the deadline expires, which is what makes
    /// `SO_RCVTIMEO` mean something: previously the timeout was compared
    /// against an elapsed time measured inside a single call that always read
    /// zero, so it could never fire.
    pub recv_deadline_ms: core::sync::atomic::AtomicU32,
    pub non_blocking: core::sync::atomic::AtomicBool,
}

impl Inode for SocketInode {
    fn kind(&self) -> InodeKind {
        InodeKind::File
    }

    fn size(&self) -> u64 {
        0
    }

    fn as_socket(&self) -> Option<SocketHandle> {
        Some(*self.handle.lock())
    }

    fn is_udp_socket(&self) -> bool {
        self.is_udp
    }

    fn is_icmp_socket(&self) -> bool {
        self.is_icmp
    }

    fn set_socket_remote_endpoint(&self, endpoint: smoltcp::wire::IpEndpoint) -> KResult<()> {
        *self.remote_endpoint.lock() = Some(endpoint);
        Ok(())
    }

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        match cmd {
            SO_RCVTIMEO => {
                self.recv_timeout_ms.store(arg as u32, core::sync::atomic::Ordering::Relaxed);
                Ok(0)
            }
            FIONBIO => {
                self.non_blocking.store(arg != 0, core::sync::atomic::Ordering::Relaxed);
                Ok(0)
            }
            _ => Err(KError::NotSupported),
        }
    }

    fn bind(&self, port: u16) -> KResult<()> {
        *self.local_port.lock() = Some(port);
        let handle = *self.handle.lock();
        if self.is_udp {
            let mut guard = crate::drivers::wifi::NET_SOCKETS.lock();
            if let Some(sockets) = guard.as_mut() {
                let sock = sockets.get_mut::<smoltcp::socket::udp::Socket>(handle);
                sock.bind(port).map_err(|_| KError::InvalidArgument)?;
            }
        } else if self.is_icmp {
            let mut guard = crate::drivers::wifi::NET_SOCKETS.lock();
            if let Some(sockets) = guard.as_mut() {
                let sock = sockets.get_mut::<smoltcp::socket::icmp::Socket>(handle);
                sock.bind(smoltcp::socket::icmp::Endpoint::Ident(port)).map_err(|_| KError::InvalidArgument)?;
            }
        }
        Ok(())
    }

    fn listen(&self, _backlog: i32) -> KResult<()> {
        if self.is_udp || self.is_icmp {
            return Err(KError::NotSupported);
        }
        let port = self.local_port.lock().ok_or(KError::InvalidArgument)?;
        let handle = *self.handle.lock();
        let mut guard = crate::drivers::wifi::NET_SOCKETS.lock();
        if let Some(sockets) = guard.as_mut() {
            let sock = sockets.get_mut::<smoltcp::socket::tcp::Socket>(handle);
            sock.listen(port).map_err(|_| KError::InvalidArgument)?;
        }
        Ok(())
    }

    fn accept(&self) -> KResult<Arc<dyn Inode>> {
        if self.is_udp || self.is_icmp {
            return Err(KError::NotSupported);
        }

        let handle = *self.handle.lock();

        {
            let mut guard = crate::drivers::wifi::NET_SOCKETS.lock();
            if let Some(sockets) = guard.as_mut() {
                let sock = sockets.get_mut::<smoltcp::socket::tcp::Socket>(handle);
                if sock.state() == smoltcp::socket::tcp::State::Closed {
                    return Err(KError::IoError);
                }
                if !(sock.is_active() && sock.state() == smoltcp::socket::tcp::State::Established) {
                    return Err(KError::WouldBlock);
                }
            } else {
                return Err(KError::IoError);
            }
        }

        let local_port = self.local_port.lock().ok_or(KError::InvalidArgument)?;

        let mut guard = crate::drivers::wifi::NET_SOCKETS.lock();
        let sockets = guard.as_mut().ok_or(KError::IoError)?;

        let rx_buf = smoltcp::socket::tcp::SocketBuffer::new(alloc::vec![0; 4096]);
        let tx_buf = smoltcp::socket::tcp::SocketBuffer::new(alloc::vec![0; 4096]);
        let mut new_sock = smoltcp::socket::tcp::Socket::new(rx_buf, tx_buf);
        new_sock.listen(local_port).map_err(|_| KError::IoError)?;
        let new_handle = sockets.add(new_sock);

        let mut current_handle_guard = self.handle.lock();
        let connected_handle = *current_handle_guard;
        *current_handle_guard = new_handle;

        let accepted_inode = Arc::new(SocketInode {
            handle: KMutex::new(connected_handle),
            is_udp: false,
            is_icmp: false,
            remote_endpoint: KMutex::new(None),
            local_port: KMutex::new(Some(local_port)),
            recv_timeout_ms: core::sync::atomic::AtomicU32::new(0),
            recv_deadline_ms: core::sync::atomic::AtomicU32::new(0),
            non_blocking: core::sync::atomic::AtomicBool::new(false),
        });
        Ok(accepted_inode)
    }

    fn read_at(&self, _off: u64, buf: &mut [u8]) -> KResult<usize> {
        let handle = *self.handle.lock();
        let timeout_ms = self.recv_timeout_ms.load(core::sync::atomic::Ordering::Relaxed);

        let mut guard = crate::drivers::wifi::NET_SOCKETS.lock();
        if let Some(sockets) = guard.as_mut() {
            if self.is_icmp {
                let sock = sockets.get_mut::<smoltcp::socket::icmp::Socket>(handle);
                if sock.can_recv() {
                    if let Ok((n, _remote_ip)) = sock.recv_slice(buf) {
                        self.recv_deadline_ms.store(0, core::sync::atomic::Ordering::Relaxed);
                        return Ok(n);
                    }
                }
            } else if self.is_udp {
                let sock = sockets.get_mut::<smoltcp::socket::udp::Socket>(handle);
                if sock.can_recv() {
                    if let Ok((n, _remote_ep)) = sock.recv_slice(buf) {
                        self.recv_deadline_ms.store(0, core::sync::atomic::Ordering::Relaxed);
                        return Ok(n);
                    }
                }
            } else {
                let sock = sockets.get_mut::<smoltcp::socket::tcp::Socket>(handle);
                if sock.can_recv() {
                    if let Ok(n) = sock.recv_slice(buf) {
                        self.recv_deadline_ms.store(0, core::sync::atomic::Ordering::Relaxed);
                        return Ok(n);
                    }
                }
                if !sock.is_open() || sock.state() == smoltcp::socket::tcp::State::CloseWait {
                    return Ok(0);
                }
            }
        }
        drop(guard);

        // No data yet. With a timeout configured, the first such attempt starts
        // the clock and every later one is measured against it, so a caller that
        // retries eventually gets Timeout instead of waiting forever.
        if timeout_ms > 0 {
            let now = crate::arch::xtensa::timer::uptime_ms() as u32;
            let deadline = self
                .recv_deadline_ms
                .load(core::sync::atomic::Ordering::Relaxed);
            if deadline == 0 {
                self.recv_deadline_ms.store(
                    now.saturating_add(timeout_ms),
                    core::sync::atomic::Ordering::Relaxed,
                );
            } else if now >= deadline {
                self.recv_deadline_ms
                    .store(0, core::sync::atomic::Ordering::Relaxed);
                return Err(KError::Timeout);
            }
        }

        Err(KError::WouldBlock)
    }

    fn write_at(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        let handle = *self.handle.lock();
        let mut guard = crate::drivers::wifi::NET_SOCKETS.lock();
        if let Some(sockets) = guard.as_mut() {
            if self.is_icmp {
                let sock = sockets.get_mut::<smoltcp::socket::icmp::Socket>(handle);
                let ep_guard = self.remote_endpoint.lock();
                if let Some(ep) = *ep_guard {
                    if sock.can_send() {
                        if let Ok(_) = sock.send_slice(buf, ep.addr) {
                            return Ok(buf.len());
                        }
                    }
                } else {
                    return Err(KError::InvalidArgument);
                }
            } else if self.is_udp {
                let sock = sockets.get_mut::<smoltcp::socket::udp::Socket>(handle);
                let ep_guard = self.remote_endpoint.lock();
                if let Some(ep) = *ep_guard {
                    if sock.can_send() {
                        if let Ok(_) = sock.send_slice(buf, ep) {
                            return Ok(buf.len());
                        }
                    }
                } else {
                    return Err(KError::InvalidArgument);
                }
            } else {
                let sock = sockets.get_mut::<smoltcp::socket::tcp::Socket>(handle);
                if sock.can_send() {
                    if let Ok(n) = sock.send_slice(buf) {
                        return Ok(n);
                    }
                }
                if !sock.is_open() {
                    return Err(KError::IoError);
                }
            }
        }
        drop(guard);

        Err(KError::WouldBlock)
    }

    fn readdir(&self, _index: usize) -> KResult<Option<DirEntry>> {
        Err(KError::NotADirectory)
    }

    fn lookup(&self, _name: &str) -> KResult<Arc<dyn Inode>> {
        Err(KError::NotADirectory)
    }

    fn create(&self, _name: &str, _kind: InodeKind) -> KResult<Arc<dyn Inode>> {
        Err(KError::PermissionDenied)
    }

    fn unlink(&self, _name: &str) -> KResult<()> {
        Err(KError::PermissionDenied)
    }
}

impl Drop for SocketInode {
    fn drop(&mut self) {
        let handle = *self.handle.lock();
        let mut guard = crate::drivers::wifi::NET_SOCKETS.lock();
        if let Some(sockets) = guard.as_mut() {
            if !self.is_udp && !self.is_icmp {
                let sock = sockets.get_mut::<smoltcp::socket::tcp::Socket>(handle);
                sock.close();
            }
            sockets.remove(handle);
        }
    }
}
