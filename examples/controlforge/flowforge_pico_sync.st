(* ControlForge ST bridge:
   Reads live MakerPLC Pico 2 silicon variables over USB engineering target,
   blasts sub-millisecond MIDI Note On/Off + CC 74 over UDP :7426 into FlowForge,
   and receives live stereo peak + bass/mid/high FFT audio telemetry back on UDP :7428. *)
PROGRAM FlowForge_Pico_Sync
VAR
    init_done    : BOOL := FALSE;
    udp_ok       : BOOL := FALSE;
    scan_cnt     : DINT := 0;
    pico_scan    : DINT := 0;
    pico_step    : INT  := 0;
    pico_gate    : INT  := 0;
    pico_note    : INT  := 48;
    pico_vel     : INT  := 115;
    pico_cc      : INT  := 64;
    prev_gate    : INT  := 0;
    prev_note    : INT  := -1;
    prev_cc      : INT  := -1;
    midi_tx_cnt  : DINT := 0;
    telem_rx_cnt : DINT := 0;
    ff_peak_l    : REAL := 0.0;
    ff_bass      : REAL := 0.0;
    ff_mid       : REAL := 0.0;
    ff_high      : REAL := 0.0;
    ff_voices    : INT  := 0;
    resp         : ANY;
    vals         : ANY;
    telem_str    : STRING := '';
    payload      : STRING := '';
    pico_req     : STRING := '{"names":["PICOMIDISIM.SCANCOUNT","PICOMIDISIM.STEPIDX","PICOMIDISIM.SIMGATE","PICOMIDISIM.SIMNOTE","PICOMIDISIM.SIMVEL","PICOMIDISIM.SIMCUTOFFCC"]}';
END_VAR

scan_cnt := scan_cnt + 1;

IF NOT init_done THEN
    udp_ok := UDP_OPEN('ff', ':7428');
    UDP_CONNECT('ff', '127.0.0.1:7426');
    UDP_SEND_STR('ff', '{"op":"sub_telemetry","port":7428}');
    init_done := TRUE;
END_IF;

(* Replace <YOUR_PICO2_SERIAL> below with your connected MakerPLC Pico 2 serial number *)
resp := HTTP_POST_JSON('http://127.0.0.1:8095/api/engineering-targets/<YOUR_PICO2_SERIAL>/variables/bulk', pico_req, 1);
vals := JSON_GET(resp, 'values');
pico_scan := MAP_GET(vals, 'PICOMIDISIM.SCANCOUNT');
pico_step := MAP_GET(vals, 'PICOMIDISIM.STEPIDX');
pico_gate := MAP_GET(vals, 'PICOMIDISIM.SIMGATE');
pico_note := MAP_GET(vals, 'PICOMIDISIM.SIMNOTE');
pico_vel  := MAP_GET(vals, 'PICOMIDISIM.SIMVEL');
pico_cc   := MAP_GET(vals, 'PICOMIDISIM.SIMCUTOFFCC');

IF (pico_gate = 1) AND ((prev_gate = 0) OR (pico_note <> prev_note)) THEN
    IF (prev_gate = 1) AND (prev_note >= 0) THEN
        payload := CONCAT('{"op":"note_off","note":', INT_TO_STRING(prev_note), '}');
        UDP_SEND_STR('ff', payload);
        midi_tx_cnt := midi_tx_cnt + 1;
    END_IF;
    payload := CONCAT('{"op":"note_on","note":', INT_TO_STRING(pico_note), ',"vel":', INT_TO_STRING(pico_vel), '}');
    UDP_SEND_STR('ff', payload);
    midi_tx_cnt := midi_tx_cnt + 1;
    prev_note := pico_note;
ELSIF (pico_gate = 0) AND (prev_gate = 1) AND (prev_note >= 0) THEN
    payload := CONCAT('{"op":"note_off","note":', INT_TO_STRING(prev_note), '}');
    UDP_SEND_STR('ff', payload);
    midi_tx_cnt := midi_tx_cnt + 1;
END_IF;
prev_gate := pico_gate;

IF (pico_cc > 0) AND (pico_cc <> prev_cc) THEN
    payload := CONCAT('{"op":"cc","cc":74,"val":', INT_TO_STRING(pico_cc), '}');
    UDP_SEND_STR('ff', payload);
    midi_tx_cnt := midi_tx_cnt + 1;
    prev_cc := pico_cc;
END_IF;

WHILE UDP_RECV_COUNT('ff') > 0 DO
    telem_str := UDP_RECV_STR('ff');
    IF LEN(telem_str) > 2 THEN
        ff_peak_l := JSON_GET_REAL(telem_str, 'peak_l');
        ff_bass   := JSON_GET_REAL(telem_str, 'bass');
        ff_mid    := JSON_GET_REAL(telem_str, 'mid');
        ff_high   := JSON_GET_REAL(telem_str, 'high');
        ff_voices := JSON_GET_INT(telem_str, 'voices');
        telem_rx_cnt := telem_rx_cnt + 1;
    END_IF;
END_WHILE;
END_PROGRAM
