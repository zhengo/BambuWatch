# Build 15 artwork. Rebuild only when the brand artwork changes, using Windows PowerShell / pwsh -STA.
# Geometry uses the original Icon Composer coordinate system (1024 x 1024).
using namespace System.Windows
using namespace System.Windows.Media
using namespace System.Windows.Media.Imaging
using namespace System.IO
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationCore
$bedPath = 'M482 391Q512 376 542 391L833 520Q875 542 833 564L542 698Q512 712 482 698L191 564Q149 542 191 520Z'
$cutPath = 'M464 340H560L680 487Q698 509 680 530L548 594Q512 610 476 594L344 530Q326 509 344 487Z'
$bodyPath = 'M360 254H664Q696 254 696 286V339Q696 365 670 365H354Q328 365 328 339V286Q328 254 360 254Z'
$tipPath = 'M394 397H630L543 497Q512 529 481 497Z'
$palettes = [ordered]@{
    BambuWatch = '#5bf8bb','#0cbd94','#00695f','#009079'
    Offline = '#adbcc5','#748692','#3c4d5a','#566872'
    Idle = '#71d7ff','#2883e4','#134991','#1566b8'
    Warning = '#ffd268','#ee8a09','#a04400','#c45b02'
    Error = '#ff9284','#e93839','#941331','#b7162a'
}
function New-IconGradient($a,$b,$x,$mid=$null) {
    $g=[LinearGradientBrush]::new([Color]$a,[Color]$b,[Point]::new(0,0),[Point]::new($x,1))
    if($mid){$g.GradientStops.Add([GradientStop]::new([Color]$mid,0.47))}
    return $g
}
function New-IconFrame([string]$name,[int]$size) {
    $palette = $palettes[$name]
    $small = $size -le 24
    $bg = New-IconGradient $palette[0] $palette[2] 0.72 $palette[1]
    $ivory = New-IconGradient '#ffffff' '#d4fff1' 0.35
    $bed = [Geometry]::Parse($bedPath)
    $cut = [Geometry]::Parse($cutPath)
    $body = [Geometry]::Parse($bodyPath)
    $tip = [Geometry]::Parse($tipPath)
    $cap = [RectangleGeometry]::new([Rect]::new(391,153,242,69),19,19)
    $ink = [SolidColorBrush]::new([Color]$palette[3])
    $outline = [Pen]::new([Brushes]::White, $(if($small){56}else{42}))
    $visual = [DrawingVisual]::new()
    $dc = $visual.RenderOpen()
    $oversample = if($size -le 64){8}else{4}
    $side = $size * $oversample
    $scale = $side / 1024.0
    $dc.PushTransform([ScaleTransform]::new($scale,$scale))
    $dc.DrawRoundedRectangle($bg,$null,[Rect]::new(0,0,1024,1024),225,225)
    $rim = New-IconGradient '#77ffffff' '#0cffffff' 0.25
    $dc.DrawRoundedRectangle($null,[Pen]::new($rim,9),[Rect]::new(6,6,1012,1012),219,219)
    if(!$small){
        $dc.PushTransform([TranslateTransform]::new(0,15))
        foreach($shape in @($bed,$cap,$body,$tip)){
            $dc.DrawGeometry([Brush]'#19003b36',[Pen]::new([Brush]'#0f003b36',18),$shape)
        }
        $dc.Pop()
    }
    # Draw the two translucent lower plates, then the outlined plate and nozzle.
    foreach($offset in @(172,85)){
        $opacity=if($offset -eq 172){0.46}else{0.78}
        $dc.PushTransform([TranslateTransform]::new(0,$offset))
        $dc.PushOpacity($opacity)
        $dc.DrawGeometry($ivory,$null,$bed)
        $dc.Pop()
        $dc.Pop()
    }
    $dc.DrawGeometry($ink,$outline,$bed)
    $dc.DrawGeometry($ink,$null,$cut)
    if($small){
        # Leave a distinct gap above the body even at 16 pixels.
        $cap = [RectangleGeometry]::new([Rect]::new(391,140,242,68),19,19)
        $ivory=[Brushes]::White
    }
    foreach($shape in @($cap,$body,$tip)){
        $dc.DrawGeometry($ivory,$null,$shape)
        if(!$small){$dc.DrawGeometry($null,[Pen]::new($rim,7),$shape)}
    }
    if($name -in 'Warning','Error'){
        # Contrast and punctuation keep warning states distinct from the ordinary icon.
        $dc.DrawEllipse($ink,[Pen]::new([Brushes]::White,33),[Point]::new(807,797),192,192)
        $dc.DrawRoundedRectangle([Brushes]::White,$null,[Rect]::new(770,658,74,158),24,24)
        $dc.DrawEllipse([Brushes]::White,$null,[Point]::new(807,890),38,38)
    }
    $dc.Pop()
    $dc.Close()
    $bitmap = [RenderTargetBitmap]::new($side,$side,96,96,[PixelFormats]::Pbgra32)
    $bitmap.Render($visual)
    $frame=[TransformedBitmap]::new($bitmap,[ScaleTransform]::new(1.0/$oversample,1.0/$oversample))
    if($frame.PixelWidth -ne $size -or $frame.PixelHeight -ne $size){throw 'Bad frame size'}
    $encoder=[PngBitmapEncoder]::new()
    $encoder.Frames.Add([BitmapFrame]::Create($frame))
    $stream=[MemoryStream]::new()
    try{
        $encoder.Save($stream)
        return ,$stream.ToArray()
    }finally{$stream.Dispose()}
}
foreach($name in $palettes.Keys) {
    $sizes = @(16,20,24,28,32,40,48,56,64)
    if($name -eq 'BambuWatch'){$sizes+=@(80,96,128,256)}
    $frames = foreach($size in $sizes){New-IconFrame $name $size}
    $file=[BinaryWriter]::new([File]::Create((Join-Path $PSScriptRoot "$name.ico")))
    try {
        $file.Write([uint16]0)
        $file.Write([uint16]1)
        $file.Write([uint16]$sizes.Length)
        $pos=6+16*$sizes.Length
        for($i=0;$i -lt $sizes.Length;$i++){
            $dim=[byte]($sizes[$i] % 256)
            $file.Write([byte[]]@($dim,$dim,0,0))
            $file.Write([uint16]1)
            $file.Write([uint16]32)
            $file.Write([uint32]$frames[$i].Length)
            $file.Write([uint32]$pos)
            $pos+=$frames[$i].Length
        }
        foreach($frame in $frames){$file.Write([byte[]]$frame)}
    }finally{$file.Dispose()}
}
