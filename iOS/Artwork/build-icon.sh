#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
node <<'JS'
const fs = require('fs');
const dir = 'PrintDeck/AppIcon.icon/';
fs.mkdirSync(dir+'Assets',{recursive:true});
const original=fs.readFileSync('Artwork/Icon.html','utf8');
const [bg,white]=original.match(/<linearGradient.*?<\/linearGradient>/g);
const plate=original.match(/id="layer" d="([^"]+)"/)[1];
const [cutout,cap,body,tip]=original.split('<use href="#layer" fill=')[1].match(/<(?:path|rect) [^>]+\/>/g);
function make(name,shape,glass=true,defs=''){
 const svg='<svg version="1.1" xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">'+(defs?'<defs>'+defs+'</defs>':'')+shape+'</svg>';
 fs.writeFileSync(dir+'Assets/'+name+'.svg',svg);
 return {name,'image-name':name+'.svg',glass};
}
function group(name,layers,depth,shadow,specular=true){
 return {name,layers,lighting:'individual',specular,shadow:{kind:'neutral',opacity:shadow},translucency:{enabled:depth>0,value:depth}};
}
const gradient=make('Jade','<rect width="1024" height="1024" fill="url(#bg)"/>',false,bg);
gradient['fill-specializations']=[{value:'automatic'},...['dark','tinted'].map(appearance=>({appearance,value:{solid:'srgb:0,0,0,0'}}))];
function sheet(name,y,alpha){
 return make(name,'<path d="'+plate+'" transform="translate(0 '+y+')" opacity="'+alpha+'" fill="url(#white)"/>',true,white);
}
const upper=make('PrintBed','<path d="'+plate+'" fill="#009079" stroke="#ebfff9" stroke-width="42"/>'+cutout);
const extruder=make('Nozzle','<g fill="url(#white)">'+cap+body+tip+'</g>',true,white);
const groups=[
 group('Gradient',[gradient],0,0,false),
 group('Lower layers',[sheet('Middle',85,'.78'),sheet('Base',172,'.46')],.13,.14),
 group('Top',[upper],.08,.18),
 group('Extruder',[extruder],.08,.22)];
const icon={'fill-specializations':[{value:{'automatic-gradient':'srgb:0.0235,0.669,0.529,1'}},{appearance:'dark',value:{'automatic-gradient':'srgb:0.009,0.176,0.161,1'}}],groups:groups.reverse(),'supported-platforms':{squares:['iOS']}};
fs.writeFileSync(dir+'icon.json',JSON.stringify(icon,null,2)+'\n');
JS
