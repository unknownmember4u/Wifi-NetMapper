use crate::models::WsEventMessage;
use crate::state::AppState;
use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use monitor::MonitoringEvent;
use std::time::SystemTime;
use tokio::sync::{broadcast, watch};

/// Upgrade HTTP connection to the live monitoring event WebSocket stream.
///
/// Streams `MonitoringEvent`s produced by `LiveMonitor` over a bounded broadcast channel.
/// If a client falls behind by more than `ApiConfig::broadcast_capacity` events, the lagged
/// receiver emits a `stream_lagged` warning frame with the skipped event count and continues
/// receiving subsequent live events.
pub async fn ws_events_handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    let rx = state.event_tx.subscribe();
    let shutdown_rx = state.shutdown_rx.clone();
    ws.on_upgrade(move |socket| handle_ws_connection(socket, rx, shutdown_rx))
}

async fn handle_ws_connection(
    mut socket: WebSocket,
    mut rx: broadcast::Receiver<MonitoringEvent>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    loop {
        if *shutdown_rx.borrow() {
            let _ = send_close(&mut socket, 1001, "Server shutting down").await;
            break;
        }

        tokio::select! {
            biased;
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    let _ = send_close(&mut socket, 1001, "Server shutting down").await;
                    break;
                }
            }
            recv_res = rx.recv() => {
                match recv_res {
                    Ok(event) => {
                        let msg = WsEventMessage::from(event);
                        if !send_ws_json(&mut socket, &msg).await {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        tracing::warn!(
                            skipped = skipped,
                            "WebSocket client lagged behind broadcast channel; events were skipped"
                        );
                        let now_ms = database::system_time_to_ms(SystemTime::now()).unwrap_or(0);
                        let lag_msg = WsEventMessage::lagged(skipped, now_ms);
                        if !send_ws_json(&mut socket, &lag_msg).await {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        let _ = send_close(&mut socket, 1000, "Event stream closed").await;
                        break;
                    }
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None => {
                        break;
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        if socket.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(_)) => {
                        // Read-only event stream: ignore unsolicited client text/binary/pong frames.
                    }
                    Some(Err(e)) => {
                        tracing::debug!("WebSocket receive error (client disconnected): {}", e);
                        break;
                    }
                }
            }
        }
    }
}

async fn send_ws_json(socket: &mut WebSocket, msg: &WsEventMessage) -> bool {
    let payload = match serde_json::to_string(msg) {
        Ok(json) => json,
        Err(e) => {
            tracing::error!("Failed to serialize WebSocket event: {}", e);
            return true;
        }
    };

    if let Err(e) = socket.send(Message::Text(payload.into())).await {
        tracing::debug!("WebSocket send failed (client disconnected): {}", e);
        return false;
    }

    true
}

async fn send_close(socket: &mut WebSocket, code: u16, reason: &'static str) -> Result<(), ()> {
    socket
        .send(Message::Close(Some(CloseFrame {
            code,
            reason: reason.into(),
        })))
        .await
        .map_err(|_| ())
}
