ScriptName defaultRumbleOnActivate Extends ObjectReference
{ Written for ByroRedux as a test stand-in. Not a game file: it keeps the script
  name, property names and calls the recognizer matches, with its own values. }

Float Property cameraIntensity = 0.4 Auto
{ strength of the camera shake }
Float Property duration = 0.5 Auto
{ seconds the controller rumbles }
Bool Property repeatable = True Auto
{ whether it can fire again }
Float Property shakeLeft = 0.3 Auto
{ left motor strength }
Float Property shakeRight = 0.6 Auto
{ right motor strength }

Auto State active
  Event onActivate(ObjectReference akActivator)
    ; shake, then ignore activations until the rumble is over
    Game.shakeCamera(None, cameraIntensity, 0.0)
    Game.shakeController(shakeLeft, shakeRight, duration)
    Self.GotoState("busy")
    Utility.wait(duration)
    If repeatable == True
      Self.GotoState("active")
    Else
      Self.GotoState("inactive")
    EndIf
  EndEvent
EndState

State busy
  Event onActivate(ObjectReference akActivator)
  EndEvent
EndState

State inactive
EndState
