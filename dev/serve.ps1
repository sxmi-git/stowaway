# Shows ui/ in a browser with the made-up PC from demo.js, on this PC only.
$root = Split-Path $PSScriptRoot
$server = New-Object Net.HttpListener
$server.Prefixes.Add('http://localhost:4178/')
$server.Start()
$files = @{
    '/' = 'ui\index.html', 'text/html'; '/style.css' = 'ui\style.css', 'text/css'
    '/app.js' = 'ui\app.js', 'text/javascript'; '/map.js' = 'ui\map.js', 'text/javascript'
    '/stack.js' = 'ui\stack.js', 'text/javascript'; '/icons.js' = 'ui\icons.js', 'text/javascript'
    '/motion.js' = 'ui\motion.js', 'text/javascript'
    '/delete.js' = 'ui\delete.js', 'text/javascript'
    '/update.js' = 'ui\update.js', 'text/javascript'
    '/tags.js' = 'ui\tags.js', 'text/javascript'
    '/pieces.js' = 'ui\pieces.js', 'text/javascript'
    '/inside.js' = 'ui\inside.js', 'text/javascript'
    '/search.js' = 'ui\search.js', 'text/javascript'; '/start.js' = 'ui\start.js', 'text/javascript'
    '/demo.js' = 'dev\demo.js', 'text/javascript'
}
while ($true) {
    $context = $server.GetContext()
    $file = $files[$context.Request.Url.AbsolutePath]
    if ($file) {
        $text = [IO.File]::ReadAllText("$root\$($file[0])")
        $text = $text.Replace('<script src="map.js">', '<script src="demo.js"></script><script src="map.js">')
        $bytes = [Text.Encoding]::UTF8.GetBytes($text)
        $context.Response.ContentType = "$($file[1]); charset=utf-8"
        $context.Response.Headers.Add('Cache-Control', 'no-store')
        $context.Response.OutputStream.Write($bytes, 0, $bytes.Length)
    } else { $context.Response.StatusCode = 404 }
    $context.Response.Close()
}
