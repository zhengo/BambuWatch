"""Public PD3 mock v1 interoperability fixtures. Not valid for a live handshake."""
import base64, hashlib, json, struct
def encode(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(",",":")).encode("utf-8")

sid=bytes(range(16)).hex()
token=bytes(range(16,48)).hex()
ticket=dict(v=1,mode="mock",host="192.168.17.2",port=50321,sid=sid,token=token,
            pin=bytes(range(48,80)).hex(),issued=1800000000)
invitation=b"PD3:"+base64.b64encode(encode(ticket))
devices=[dict(name=f"{n:02} 号机",model="H2D Pro",sn=f"SIMULATED{n:04}",
              ip=f"10.0.0.{n}",code="TESTONLY") for n in (1,4,16)]
messages=[("request",{"token":token}),("pending",{"count":3}),
          ("grant",{"devices":devices}),("result",{"status":"committed","added":2,"skipped":1})]
def packet(seq,kind,body):
    b=json.dumps(dict(v=1,sid=sid,seq=seq,type=kind,body=body),ensure_ascii=False,
                 separators=(",",":"),sort_keys=True).encode("utf-8")
    return struct.pack(">I",len(b))+b
print("PD3 mock v1 · synthetic only · clock=1800000010 · existing=04")
print(invitation.decode("ascii"))
for name,raw in [("invitation",invitation)]+[(kind,packet(seq,kind,body))
                            for seq,(kind,body) in enumerate(messages,1)]:
    print(name,len(raw),hashlib.sha256(raw).hexdigest())
