* A level 1 MOSFET and a function, for the examples. Same numbers as the NC model of
* tools/check/spice_against_ngspice.py.
.model NSW NMOS(LEVEL=1 VTO=0.7 KP=110U GAMMA=0.4 LAMBDA=0.04 PHI=0.7 TOX=10N CGSO=0.3N CGDO=0.3N CJ=0.5M CJSW=0.3N)
.func soft(x,k) {k*x/(1+abs(x))}
.subckt gainstage in out params: g=10 off=0.5
B1 out 0 V={soft(V(in),g)+off}
.ends gainstage
