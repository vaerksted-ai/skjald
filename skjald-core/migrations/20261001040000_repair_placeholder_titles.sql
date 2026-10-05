-- A summary whose model left the template's title slot unfilled used to rename the meeting
-- "<Add Title here>". Put those back to the default title (local time, like the app's own).
UPDATE meetings
SET title = 'Meeting - ' ||
    CASE strftime('%m', created_at, 'localtime')
        WHEN '01' THEN 'Jan' WHEN '02' THEN 'Feb' WHEN '03' THEN 'Mar' WHEN '04' THEN 'Apr'
        WHEN '05' THEN 'May' WHEN '06' THEN 'Jun' WHEN '07' THEN 'Jul' WHEN '08' THEN 'Aug'
        WHEN '09' THEN 'Sep' WHEN '10' THEN 'Oct' WHEN '11' THEN 'Nov' ELSE 'Dec'
    END || ' ' || CAST(strftime('%d', created_at, 'localtime') AS INTEGER) || ', ' ||
    strftime('%H:%M', created_at, 'localtime')
WHERE lower(trim(title)) IN ('<add title here>', 'add title here');
