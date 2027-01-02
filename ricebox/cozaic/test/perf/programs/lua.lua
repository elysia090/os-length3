local function fib(n) if n<2 then return n end return fib(n-1)+fib(n-2) end
print(fib(30))
local t={} for i=1,200000 do t[i]=(i*7919)%200003 end table.sort(t) local s=0 for i=1,#t do s=(s*31+t[i])%1000000007 end print(s)
local p={} for i=1,60000 do p[#p+1]=string.format("%d:%s",i,("x"):rep(i%7)) end local c=table.concat(p,",") print(#c, select(2,c:gsub("%d+:x+","")))
local x=0.0 for i=1,3000000 do x=x+1/i end print(string.format("%.12f",x))
