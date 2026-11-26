program BoundsReference;

uses Math, CastleBoxes, CastleVectors;

procedure Usage;
begin
  Writeln(StdErr, 'use empty, contains, or collides with finite coordinates');
  Halt(2);
end;

function Coordinate(const Index: Integer): Single;
var
  ErrorPosition: Integer;
begin
  Val(ParamStr(Index), Result, ErrorPosition);
  if (ErrorPosition <> 0) or IsNan(Result) or IsInfinite(Result) then
    Usage;
end;

function PointAt(const Index: Integer): TVector3;
begin
  Result := Vector3(Coordinate(Index), Coordinate(Index + 1), Coordinate(Index + 2));
end;

function BoxAt(const Index: Integer): TBox3D;
begin
  Result := Box3D(PointAt(Index), PointAt(Index + 3));
end;

var
  Answer: Boolean;
begin
  if (ParamStr(1) = 'empty') and (ParamCount = 7) then
    Answer := BoxAt(2).IsEmpty
  else
  if (ParamStr(1) = 'contains') and (ParamCount = 10) then
    Answer := BoxAt(2).Contains(PointAt(8))
  else
  if (ParamStr(1) = 'collides') and (ParamCount = 13) then
    Answer := BoxAt(2).Collides(BoxAt(8))
  else
    Usage;
  Writeln(Ord(Answer));
end.
