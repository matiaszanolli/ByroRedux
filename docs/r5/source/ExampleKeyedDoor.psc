ScriptName ExampleKeyedDoor Extends ObjectReference
{ Written for ByroRedux as a test script. Not a game file. }

Bool hasOpened = False

Quest Property GateQuest Auto
MiscObject Property GateToken Auto
Float Property openDelay = 2.0 Auto
Message Property RefusedMessage Auto
ObjectReference Property linkedDoor Auto

Event onLoad()
  If hasOpened == False
    Self.blockActivation(True)
  Else
    Self.disable(False)
  EndIf
  Self.GotoState("waiting")
EndEvent

State inactive
EndState

State waiting
  Event onActivate(ObjectReference akActivator)
    If (akActivator == Game.getPlayer() as ObjectReference) && GateQuest.getStageDone(5) == True && Game.getPlayer().getItemCount(GateToken as Form) >= 1
      Self.GotoState("inactive")
      Game.getPlayer().removeItem(GateToken as Form, 1, False, None)
      Self.playAnimationAndWait("Open", "Opened")
      hasOpened = True
      Utility.wait(openDelay)
      Self.disable(False)
      linkedDoor.activate(akActivator, False)
    Else
      RefusedMessage.show()
    EndIf
  EndEvent
EndState
