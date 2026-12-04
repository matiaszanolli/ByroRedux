ScriptName ExampleStageGate Extends ReferenceAlias
{ Written for ByroRedux as a test script. Not a game file. }

Event OnActivate(ObjectReference akActionRef)
  ; advance once: stage 60 done, stage 70 not yet
  If (Self.GetOwningQuest().GetStageDone(60) == 1 as Bool) && (Self.GetOwningQuest().GetStageDone(70) == 0 as Bool)
    Self.GetOwningQuest().SetStage(70)
  EndIf
EndEvent
