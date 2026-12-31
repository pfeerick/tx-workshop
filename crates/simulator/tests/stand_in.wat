;; SPDX-License-Identifier: GPL-3.0-or-later
;;
;; A stand-in for a simulator module, written for TX Workshop's tests from the
;; list of functions in its specification. It isn't based on any firmware.
;;
;; simuStart starts a thread that copies the first four inputs to the first four
;; channels every few milliseconds and draws one screen. Channel 5 follows
;; switch SA, and channel 6 counts exceptions that were caught. simuStop writes
;; MODELS/saved.txt from that thread, through a file that simuStart opened.
;; Pressing one of its two buttons turns it on and the other off.
;;
;; It has four trims and, as a real one, doesn't check their numbers: the fifth
;; would change the first mix. The mixes are twice the channels. With switch SA
;; down it is in flight mode 1, with L1 on. Up, it is in flight mode 0 with L2 on.
;;
;; simuStart also saves the settings as they are, if there are any, and makes a
;; first model if there is none. Comments in RADIO/radio.yml change that:
;; "# refuse" makes it refuse the file, and "# one stick mode" makes it save
;; stickMode: 1 whatever the file has. It looks at the first 4096 bytes.
;;
;; Key 1 fails on purpose, and key 2 makes the thread wait for ever. After key 5,
;; simuStop draws until key 1 has been pressed and released. Key 6 has it make
;; sound as fast as it can, in blocks like a real one's.
(module
  (import "env" "memory" (memory 2 32768 shared))
  (import "env" "simuGetAnalog" (func $analog (param i32) (result i32)))
  (import "env" "simuLcdNotify" (func $lcd_notify))
  (import "env" "simuTrace" (func $trace (param i32)))
  (import "env" "simuQueueAudio" (func $audio (param i32 i32)))
  (import "env" "simuFromTheFuture" (func $future (param i32)))
  (import "wasi" "thread-spawn" (func $spawn (param i32) (result i32)))
  (import "wasi_snapshot_preview1" "path_open"
    (func $path_open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_write"
    (func $fd_write (param i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_read"
    (func $fd_read (param i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_pwrite"
    (func $fd_pwrite (param i32 i32 i32 i64 i32) (result i32)))
  (import "wasi_snapshot_preview1" "path_rename"
    (func $rename (param i32 i32 i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_close" (func $fd_close (param i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_prestat_dir_name"
    (func $dir_name (param i32 i32 i32) (result i32)))

  ;; 0 stop request, 4 thread ended, 8 switch SA, 12 screen copied, 16 file,
  ;; 20 wait for ever, 24 never changes, 32 write list, 40 bytes written,
  ;; 44 the button that is on, 48 draws when it stops, 52 key 1 since then,
  ;; 56 makes sound all the time
  (data (i32.const 64) "MODELS/saved.txt")
  (data (i32.const 96) "saved by the stand-in")
  (data (i32.const 128) "started\00")
  (data (i32.const 144) "defaults\00")
  ;; 160 file, 164 bytes read or written, 168 list of the settings, 176 list of
  ;; the model
  (data (i32.const 168) "\00\08\00\00\00\10\00\00")
  (data (i32.const 176) "\a0\07\00\00\08\00\00\00")
  (data (i32.const 1840) "RADIO/radio.yml")
  (data (i32.const 1856) "RADIO/radio_error.yml")
  (data (i32.const 1888) "MODELS/model1.yml")
  (data (i32.const 1920) "# refuse")
  (data (i32.const 1936) "# one stick mode")
  (data (i32.const 1952) "header:\0a")
  (data (i32.const 1968) "stickMode: ")
  ;; 256 channels, 320 trims, 328 added to the first mix, 512 the card's path, 1024 the screen, 1088 a block of sound,
  ;; 2048 the settings
  (global $heap (mut i32) (i32.const 65536))
  (tag $oops (param i32))

  (func (export "malloc") (param $size i32) (result i32)
    (local $address i32)
    (local.set $address (global.get $heap))
    (global.set $heap (i32.add (global.get $heap)
      (i32.and (i32.add (local.get $size) (i32.const 15)) (i32.const -16))))
    (local.get $address))
  (func (export "free") (param i32))

  (func (export "simuInit"))
  (func (export "simuFatfsSetPaths") (param i32 i32)
    ;; The path has to be the folder that was opened for the module.
    (if (call $dir_name (i32.const 3) (i32.const 512) (i32.const 64)) (then unreachable))
    (if (i32.ne (i32.load (local.get 0)) (i32.load (i32.const 512))) (then unreachable)))
  (func (export "simuCreateDefaults") (call $trace (i32.const 144)))

  ;; Where the settings have a text, or 0.
  (func $find (param $text i32) (param $length i32) (result i32)
    (local $at i32) (local $i i32)
    (local.set $at (i32.const 2048))
    (block $none
      (loop $next
        (br_if $none (i32.gt_u (i32.add (local.get $at) (local.get $length))
          (i32.add (i32.const 2048) (i32.load (i32.const 164)))))
        (local.set $i (i32.const 0))
        (loop $same
          (if (i32.eq (i32.load8_u (i32.add (local.get $at) (local.get $i)))
                (i32.load8_u (i32.add (local.get $text) (local.get $i))))
            (then
              (local.set $i (i32.add (local.get $i) (i32.const 1)))
              (br_if $same (i32.lt_u (local.get $i) (local.get $length)))
              (return (local.get $at)))))
        (local.set $at (i32.add (local.get $at) (i32.const 1)))
        (br $next)))
    (i32.const 0))
  (func $close (if (call $fd_close (i32.load (i32.const 160))) (then unreachable)))

  (func $load_settings
    (local $stick_mode i32)
    (if (call $path_open (i32.const 3) (i32.const 1) (i32.const 1840) (i32.const 15)
          (i32.const 0) (i64.const 66) (i64.const 0) (i32.const 0) (i32.const 160))
      (then return))
    (if (call $fd_read (i32.load (i32.const 160)) (i32.const 168) (i32.const 1) (i32.const 164))
      (then unreachable))
    (if (call $find (i32.const 1920) (i32.const 8))
      (then
        (call $close)
        (if (call $rename (i32.const 3) (i32.const 1840) (i32.const 15)
              (i32.const 3) (i32.const 1856) (i32.const 21))
          (then unreachable))
        (return)))
    (local.set $stick_mode (call $find (i32.const 1968) (i32.const 11)))
    (if (i32.and (i32.ne (local.get $stick_mode) (i32.const 0))
          (i32.ne (call $find (i32.const 1936) (i32.const 16)) (i32.const 0)))
      (then (i32.store8 (i32.add (local.get $stick_mode) (i32.const 11)) (i32.const 49))))
    (i32.store (i32.const 172) (i32.load (i32.const 164)))
    (if (call $fd_pwrite (i32.load (i32.const 160)) (i32.const 168) (i32.const 1) (i64.const 0)
          (i32.const 164))
      (then unreachable))
    (call $close)
    ;; Fails if there is one.
    (if (call $path_open (i32.const 3) (i32.const 1) (i32.const 1888) (i32.const 17)
          (i32.const 5) (i64.const 64) (i64.const 0) (i32.const 0) (i32.const 160))
      (then return))
    (if (call $fd_write (i32.load (i32.const 160)) (i32.const 176) (i32.const 1) (i32.const 164))
      (then unreachable))
    (call $close))

  (func (export "simuStart") (param i32 i32)
    (call $load_settings)
    (if (call $path_open (i32.const 3) (i32.const 1) (i32.const 64) (i32.const 16)
          (i32.const 9) (i64.const 64) (i64.const 0) (i32.const 0) (i32.const 16))
      (then unreachable))
    (if (i32.lt_s (call $spawn (i32.const 7)) (i32.const 1)) (then unreachable)))

  (func (export "simuStop")
    (i32.atomic.store (i32.const 0) (i32.const 1))
    (drop (memory.atomic.notify (i32.const 0) (i32.const 1)))
    (loop $wait
      (drop (memory.atomic.wait32 (i32.const 4) (i32.const 0) (i64.const -1)))
      (br_if $wait (i32.eqz (i32.atomic.load (i32.const 4))))))

  (func $throw (throw $oops (i32.const 1)))
  (func $count_exception
    (i32.store16 (i32.const 266) (i32.add (i32.load16_u (i32.const 266))
      (block $caught (result i32)
        (try_table (catch $oops $caught) (call $throw))
        (i32.const 0)))))

  (func (export "wasi_thread_start") (param i32 i32)
    (local $i i32)
    (if (i32.ne (local.get 1) (i32.const 7)) (then unreachable))
    (call $trace (i32.const 128))
    (call $audio (i32.const 96) (i32.const 4))
    ;; A red screen, 8 dots by 4.
    (memory.fill (i32.const 1024) (i32.const 0) (i32.const 64))
    (memory.fill (i32.const 1088) (i32.const 1) (i32.const 640))
    (loop $dots
      (i32.store16 (i32.add (i32.const 1024) (local.get $i)) (i32.const 0xF800))
      (local.set $i (i32.add (local.get $i) (i32.const 2)))
      (br_if $dots (i32.lt_u (local.get $i) (i32.const 64))))
    (call $lcd_notify)
    (loop $run
      (local.set $i (i32.const 0))
      (loop $channels
        (i32.store16
          (i32.add (i32.const 256) (i32.mul (local.get $i) (i32.const 2)))
          (i32.div_s (i32.sub (call $analog (local.get $i)) (i32.const 2048)) (i32.const 2)))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br_if $channels (i32.lt_u (local.get $i) (i32.const 4))))
      (i32.store16 (i32.const 264)
        (i32.mul (i32.atomic.load (i32.const 8)) (i32.const 1024)))
      (call $count_exception)
      (if (i32.atomic.load (i32.const 20))
        (then (drop (memory.atomic.wait32 (i32.const 24) (i32.const 0) (i64.const -1)))))
      (if (i32.atomic.load (i32.const 56))
        (then (call $audio (i32.const 1088) (i32.const 640)))
        (else (drop (memory.atomic.wait32 (i32.const 0) (i32.const 0) (i64.const 2000000)))))
      (br_if $run (i32.eqz (i32.atomic.load (i32.const 0)))))
    (if (i32.atomic.load (i32.const 48))
      (then (loop $leave
        (call $lcd_notify)
        (drop (memory.atomic.wait32 (i32.const 24) (i32.const 0) (i64.const 2000000)))
        (br_if $leave (i32.ne (i32.atomic.load (i32.const 52)) (i32.const 2))))))
    (i32.store (i32.const 32) (i32.const 96))
    (i32.store (i32.const 36) (i32.const 21))
    (if (call $fd_write (i32.load (i32.const 16)) (i32.const 32) (i32.const 1) (i32.const 40))
      (then unreachable))
    (if (call $fd_close (i32.load (i32.const 16))) (then unreachable))
    (i32.atomic.store (i32.const 4) (i32.const 1))
    (drop (memory.atomic.notify (i32.const 4) (i32.const 1))))

  (func (export "simuSetKey") (param i32 i32)
    (if (i32.eq (local.get 0) (i32.const 1))
      (then
        (if (i32.eqz (i32.atomic.load (i32.const 0))) (then unreachable))
        (if (local.get 1)
          (then (i32.atomic.store (i32.const 52) (i32.const 1)))
          (else (if (i32.atomic.load (i32.const 52))
            (then (i32.atomic.store (i32.const 52) (i32.const 2))))))))
    (if (i32.eq (local.get 0) (i32.const 5))
      (then (i32.atomic.store (i32.const 48) (i32.const 1))))
    (if (i32.eq (local.get 0) (i32.const 2))
      (then (i32.atomic.store (i32.const 20) (i32.const 1))))
    (if (i32.eq (local.get 0) (i32.const 6))
      (then (i32.atomic.store (i32.const 56) (local.get 1))))
    (if (i32.eq (local.get 0) (i32.const 4)) (then (call $future (i32.const 0)))))
  (func (export "simuSetSwitch") (param i32 i32)
    (if (i32.eqz (local.get 0))
      (then (i32.atomic.store (i32.const 8) (local.get 1))))
    ;; Buttons are the switches from 20, so that nothing takes a real radio's
    ;; number for granted.
    (if (i32.and (i32.ge_s (local.get 0) (i32.const 20)) (i32.eq (local.get 1) (i32.const 1)))
      (then (i32.store (i32.const 44) (i32.sub (local.get 0) (i32.const 20))))))
  (func (export "simuGetNumCustomSwitches") (result i32) (i32.const 2))
  (func (export "simuGetCustomSwitchIndex") (param i32) (result i32)
    (i32.add (local.get 0) (i32.const 20)))
  (func $lit (export "simuGetCustomSwitchState") (param i32) (result i32)
    (i32.eq (local.get 0) (i32.load (i32.const 44))))
  ;; Orange when it is on, and a dark blue when it is off.
  (func (export "simuGetCustomSwitchColor") (param i32) (result i32)
    (select (i32.const 0xFF8000) (i32.const 0x000040) (call $lit (local.get 0))))
  (func (export "simuRotaryEncoderEvent") (param i32))

  (func $trim_address (param $trim i32) (result i32)
    (i32.add (i32.const 320) (i32.mul (local.get $trim) (i32.const 2))))
  (func $trim (export "simuGetTrimValue") (param i32) (result i32)
    (i32.load16_s (call $trim_address (local.get 0))))
  (func $set_trim (export "simuSetTrimValue") (param i32 i32)
    (i32.store16 (call $trim_address (local.get 0)) (local.get 1)))
  (func (export "simuGetTrimRange") (result i32) (i32.const 128))
  (func (export "simuSetTrim") (param $button i32) (param $down i32)
    (local $trim i32)
    (local.set $trim (i32.shr_u (local.get $button) (i32.const 1)))
    (if (local.get $down)
      (then (call $set_trim (local.get $trim) (i32.add (call $trim (local.get $trim))
        (select (i32.const 2) (i32.const -2) (i32.and (local.get $button) (i32.const 1))))))))
  (func (export "simuCopyMixOutputs") (param $to i32) (param i32) (result i32)
    (local $i i32)
    (loop $mixes
      (i32.store16 (i32.add (local.get $to) (local.get $i))
        (i32.mul (i32.load16_s (i32.add (i32.const 256) (local.get $i))) (i32.const 2)))
      (local.set $i (i32.add (local.get $i) (i32.const 2)))
      (br_if $mixes (i32.lt_u (local.get $i) (i32.const 8))))
    (i32.store16 (local.get $to)
      (i32.add (i32.load16_s (local.get $to)) (i32.load16_s (i32.const 328))))
    (i32.const 4))
  (func $flight_mode (export "simuGetFlightMode") (result i32)
    (i32.eq (i32.atomic.load (i32.const 8)) (i32.const 1)))
  (func (export "simuCopyLogicalSwitches") (param i32 i32) (result i32)
    (i32.store8 (local.get 0) (call $flight_mode))
    (i32.store8 offset=1 (local.get 0) (i32.eqz (call $flight_mode)))
    (i32.const 2))
  ;; GV1 is 12.5%, or 12.6% in flight mode 1. GV2 is -7.
  (func (export "simuGetNumGVars") (result i32) (i32.const 2))
  (func (export "simuGetGVar") (param $variable i32) (param $mode i32) (result i32)
    (i32.or (i32.shl (local.get $mode) (i32.const 16))
      (if (result i32) (local.get $variable)
        (then (i32.const 0xFFF9))
        (else (i32.or (i32.const 0x0500_0000)
          (i32.add (i32.const 125) (local.get $mode)))))))
  (func (export "simuTouchDown") (param i32 i32))
  (func (export "simuTouchUp"))

  (func (export "simuLcdGetWidth") (result i32) (i32.const 8))
  (func (export "simuLcdGetHeight") (result i32) (i32.const 4))
  (func (export "simuLcdGetDepth") (result i32) (i32.const 16))
  (func (export "simuLcdCopy") (param i32 i32) (result i32)
    (memory.copy (local.get 0) (i32.const 1024) (local.get 1))
    (local.get 1))
  (func (export "simuLcdFlushed") (i32.atomic.store (i32.const 12) (i32.const 1)))
  (func (export "simuCopyChannelOutputs") (param i32 i32) (result i32)
    (memory.copy (local.get 0) (i32.const 256) (i32.const 12))
    (i32.const 6)))
