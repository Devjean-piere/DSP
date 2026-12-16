# BandEq DSP & Control Protocol

A mini DSP for PipeWire with a little bit of nothing. It uses custom Biquad Direct Form 1 implementations – and it's absolute cinema.

## Overview

This project pairs a 3-band EQ audio pipeline (`Low`, `Mid`, `High`) with a custom proc-macro-generated binary protocol (`BandEqProtocol`) over UDP (`127.0.0.1:9001`) for reading and updating filter gains from clients or a TUI.

## Wire Protocol Layout

Every packet starts with a shared **Header** (`magic_byte` + `msg_type`), followed by a message-specific **Payload**:

<table>
  <thead>
    <tr>
      <th>Packet Type</th>
      <th>Header</th>
      <th>Payload</th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <td><strong><code>get</code></strong> (<code>wire = 1</code>)</td>
      <td><code>magic_byte</code> + <code>msg_type: u8 (1)</code></td>
      <td><code>r_id: u16</code></td>
    </tr>
    <tr>
      <td><strong><code>set</code></strong> (<code>wire = 2</code>)</td>
      <td><code>magic_byte</code> + <code>msg_type: u8 (2)</code></td>
      <td><code>gain_low: f32</code> · <code>gain_mid: f32</code> · <code>gain_high: f32</code></td>
    </tr>
    <tr>
      <td><strong><code>get_return</code></strong> (<code>wire = 3</code>)</td>
      <td><code>magic_byte</code> + <code>msg_type: u8 (3)</code></td>
      <td><code>r_id: u16</code> · <code>gain_low: f32</code> · <code>gain_mid: f32</code> · <code>gain_high: f32</code></td>
    </tr>
  </tbody>
</table>

### Request / Response Flow

<pre class="protocol-flow">
<strong>Client / TUI</strong>                                      <strong>Daemon (UDP 127.0.0.1:9001)</strong>
     │                                                           │
     ├─── <code>get</code> (wire=1, r_id) ───────────────────────────────────►│
     │◄── <code>get_return</code> (wire=3, r_id, gain_low, mid, high) ────────┤
     │                                                           │
     ├─── <code>set</code> (wire=2, gain_low, gain_mid, gain_high) ──────────►│  (updates EQ gains)
</pre>

## Schema Reference

* **Header:** `magic_byte` (`MagicByte`) and `msg_type` (`u8`) selecting the packet variant.
* **`get` (`1` / `payload1`):** Requests current gains using `r_id: u16`.
* **`set` (`2` / `payload2`):** Sets `gain_low: f32`, `gain_mid: f32`, and `gain_high: f32`.
* **`get_return` (`3` / `payload3`):** Replies with `r_id: u16` and the current `gain_low: f32`, `gain_mid: f32`, and `gain_high: f32`.