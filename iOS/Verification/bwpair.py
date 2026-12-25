"""Offline BWPair/1 wire fixture only. Never connect this simulator to a socket."""
import base64, hashlib, json, re, struct, unittest

SID = bytes(range(16))
HINT = "0012"
PIN = "00345678"
PROVER, VERIFIER = b"BWPair/1/windows", b"BWPair/1/ios"
BINDING = bytes(range(32))
CTX = b"BWPair/1/ios-to-windows" + SID + HINT.encode() + BINDING
IDS = ["11"*16, "22"*16]
TYPES = ["shareP","shareV","confirmP","offer","accept","grant","result"]

def require(test):
    if not test:
        raise ValueError("invalid")

def unique(pairs):
    require(len(dict(pairs)) == len(pairs))
    return dict(pairs)

def derive(pin):
    require(re.fullmatch("[0-9]{8}",pin))
    source = b"".join(struct.pack("<Q",len(v))+v for v in [pin.encode(),PROVER,VERIFIER])
    return hashlib.pbkdf2_hmac("sha256",source,SID,100000,80)

def frame(seq,body,kind=None):
    data=json.dumps(dict(v=1,sid=SID.hex(),seq=seq,type=kind or TYPES[seq-1],body=body),
                    ensure_ascii=False,separators=(",",":")).encode()
    return struct.pack(">I",len(data))+data

def read(raw):
    require(4<len(raw)<=65540 and int.from_bytes(raw[:4],"big")==len(raw)-4)
    d=json.loads(raw[4:].decode("utf8"),object_pairs_hook=unique,
                 parse_constant=lambda _:require(False))
    require(isinstance(d,dict) and set(d)=={"v","sid","seq","type","body"})
    require(type(d["v"]) is int and d["v"]==1 and d["sid"]==SID.hex())
    require(type(d["seq"]) is int and isinstance(d["body"],dict))
    return d

def select(candidates):
    matches={sid for hint,sid in candidates if hint==HINT}
    require(len(matches)==1)
    return matches.pop()

class Mock:
    # No PAKE, no keys, no real devices. The first three frames are shape checks only.
    def __init__(self):
        self.seq=1
        self.finished=False
        self.selection=[]
        self.receipt="not sent"
    def accept(self,raw,peer,elapsed=1,confirmed=False,match=True,save=True):
        require(not self.finished)
        try:
            d=read(raw)
            n=self.seq
            require(n==d["seq"] and elapsed<120 and (n>3 or elapsed<10))
            body=d["body"]
            if d["type"] in ("cancel","error"):
                require(n>=4 and set(body)=={"reason"} and body["reason"] in
                        ["cancelled","expired","conflict","invalid","saveFailed"])
                self.finished=True
                return
            require(d["type"]==TYPES[n-1] and peer==("windows" if n%2 else "ios"))
            if n<=3:
                fields=[{"X":65},{"Y":65,"confirmV":32},{"confirmP":32}][n-1]
                require(set(fields)==set(body))
                for k,size in fields.items():
                    data=base64.b64decode(body[k],validate=True)
                    require(len(data)==size and base64.b64encode(data).decode()==body[k])
                    if size==65: require(data[0]==4)
            elif n==4:
                require(body==OFFER)
            elif n==5:
                require(set(body)=={"selection"} and confirmed and match)
                last=-1
                for item in body["selection"]:
                    require(set(item)=={"id","action"} and item["action"] in ["add","update","replaceAccess"])
                    index=IDS.index(item["id"])
                    require(index>last)
                    last=index
                    self.selection.append(item)
                require(self.selection)
            elif n==6:
                require(confirmed and match and set(body)=={"entries"} and len(body["entries"])==len(self.selection))
                for item,choice in zip(body["entries"],self.selection):
                    expected=dict(choice)
                    if choice["action"]!="update": expected["accessCode"]="TESTONLY"
                    require(item==expected)
                self.receipt="unconfirmed"
            else:
                require(save and set(body)=={"status","added","updated","skipped"})
                added=sum(x["action"]=="add" for x in self.selection)
                require(all(type(body[k]) is int for k in ["added","updated","skipped"]))
                require(body==dict(status="committed",added=added,updated=len(self.selection)-added,
                                   skipped=len(IDS)-len(self.selection)))
                self.finished=True
                self.receipt="committed"
            self.seq+=1
        except Exception:
            self.finished=True
            raise

OFFER={"items":[dict(id=i,name="Unit "+str(n),model="H2D Pro",sn="SIMULATED000"+str(n),ip="10.0.0."+str(n)) for n,i in enumerate(IDS,1)]}
CHOICES=[dict(id=IDS[0],action="add"),dict(id=IDS[1],action="update")]
# Deliberately non-cryptographic placeholders.
POINT=base64.b64encode(b"\x04"+bytes(64)).decode()
TAG=base64.b64encode(bytes(32)).decode()
FIX=[{"X":POINT},{"Y":POINT,"confirmV":TAG},{"confirmP":TAG},OFFER,{"selection":CHOICES},
     {"entries":[dict(CHOICES[0],accessCode="TESTONLY"),CHOICES[1]]},
     dict(status="committed",added=1,updated=1,skipped=0)]

def run(n=7):
    m=Mock()
    for i,body in enumerate(FIX[:n],1):
        m.accept(frame(i,body),"windows" if i%2 else "ios",confirmed=True)
    return m

class Tests(unittest.TestCase):
    def test_commit(self):
        self.assertEqual(run().receipt,"committed")
        self.assertEqual(run(6).receipt,"unconfirmed")
        m=run(6)
        with self.assertRaises(ValueError): m.accept(frame(7,FIX[6]),"windows",save=False)
        self.assertEqual(m.receipt,"unconfirmed")
    def test_confirmations(self):
        for n in (5,6):
            for args in [{},{"confirmed":True,"match":False},{"confirmed":True,"elapsed":120}]:
                with self.assertRaises(ValueError):
                    run(n-1).accept(frame(n,FIX[n-1]),"windows" if n==5 else "ios",**args)
    def test_wire(self):
        for data in [b'{"a":1,"a":2}',b'\xff',b'{}',bytes(65537)]:
            with self.assertRaises(ValueError): read(len(data).to_bytes(4,"big")+data)
        for i in (1,2,3):
            with self.assertRaises(ValueError): run(i).accept(frame(i,FIX[i-1]),"windows")
        with self.assertRaises(ValueError): run(0).accept(frame(1,FIX[0]),"windows",elapsed=10)
        with self.assertRaises(ValueError): run(4).accept(frame(5,{"selection":CHOICES[::-1]}),"windows",confirmed=True)
        bad=dict(entries=[FIX[5]["entries"][0],dict(CHOICES[1],accessCode="TESTONLY")])
        with self.assertRaises(ValueError): run(5).accept(frame(6,bad),"ios",confirmed=True)
        m=run(4)
        m.accept(frame(5,{"reason":"cancelled"},"cancel"),"windows")
        self.assertTrue(m.finished)
    def test_discovery(self):
        self.assertEqual(select([(HINT,SID)]*2),SID)
        with self.assertRaises(ValueError): select([(HINT,SID),(HINT,bytes(16))])
        self.assertNotEqual(derive(PIN),derive("00345679"))

if __name__=="__main__":
    print("Synthetic SHA256 KDF, Context, offer frame:")
    for data in (derive(PIN),CTX,frame(4,OFFER)): print(hashlib.sha256(data).hexdigest())
    unittest.main()
