ScriptName ExamplePolledAlias Extends ReferenceAlias
{ Written for ByroRedux as a test script. Not a game file. }

Quest Property WatchedQuest Auto

Event OnInit()
  Self.RegisterForUpdate(3 as Float)
EndEvent

Event OnUpdate()
  If Game.GetPlayer().GetActorValue("Health") < 10 as Float
    WatchedQuest.SetStage(20)
    Self.UnregisterForUpdate()
  EndIf
EndEvent
