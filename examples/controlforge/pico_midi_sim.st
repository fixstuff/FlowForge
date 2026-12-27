(* Deployed to MakerPLC Pico 2 (RP2350) silicon via ControlForge.
   Simulates a 16-step C-Phrygian acid MIDI button controller + mod-wheel
   filter sweep (CC 74) and blinks the onboard LED (GP0) on every note gate. *)
PROGRAM PicoMidiSim
VAR_OUTPUT
    LedBeat     AT %QX0 : BOOL;
    ScanCount   : DINT := 0;
    StepIdx     : INT  := 0;
    SimGate     : BOOL := FALSE;
    SimNote     : INT  := 48;
    SimVel      : INT  := 115;
    SimCutoffCC : INT  := 64;
END_VAR
VAR
    TickInStep  : DINT := 0;
    LfoDir      : INT  := 1;
    EnableSim   : BOOL := TRUE;
    StepTicks   : DINT := 14;
END_VAR

ScanCount := ScanCount + 1;

IF EnableSim THEN
    TickInStep := TickInStep + 1;
    IF TickInStep >= StepTicks THEN
        TickInStep := 0;
        StepIdx := (StepIdx + 1) MOD 16;
    END_IF;

    CASE StepIdx OF
        0:  SimNote := 48; SimGate := TickInStep < 9;  SimVel := 120;
        1:  SimNote := 48; SimGate := FALSE;           SimVel := 0;
        2:  SimNote := 60; SimGate := TickInStep < 7;  SimVel := 112;
        3:  SimNote := 49; SimGate := TickInStep < 8;  SimVel := 108;
        4:  SimNote := 48; SimGate := FALSE;           SimVel := 0;
        5:  SimNote := 55; SimGate := TickInStep < 9;  SimVel := 118;
        6:  SimNote := 48; SimGate := TickInStep < 6;  SimVel := 105;
        7:  SimNote := 58; SimGate := TickInStep < 8;  SimVel := 116;
        8:  SimNote := 48; SimGate := TickInStep < 9;  SimVel := 122;
        9:  SimNote := 48; SimGate := FALSE;           SimVel := 0;
        10: SimNote := 55; SimGate := TickInStep < 7;  SimVel := 110;
        11: SimNote := 56; SimGate := TickInStep < 8;  SimVel := 114;
        12: SimNote := 60; SimGate := TickInStep < 10; SimVel := 124;
        13: SimNote := 58; SimGate := TickInStep < 7;  SimVel := 108;
        14: SimNote := 55; SimGate := TickInStep < 8;  SimVel := 112;
        15: SimNote := 51; SimGate := TickInStep < 8;  SimVel := 115;
    END_CASE;

    IF (ScanCount MOD 2) = 0 THEN
        SimCutoffCC := SimCutoffCC + LfoDir;
        IF SimCutoffCC >= 114 THEN
            SimCutoffCC := 114;
            LfoDir := -1;
        ELSIF SimCutoffCC <= 28 THEN
            SimCutoffCC := 28;
            LfoDir := 1;
        END_IF;
    END_IF;
ELSE
    SimGate := FALSE;
END_IF;

LedBeat := SimGate;
END_PROGRAM
